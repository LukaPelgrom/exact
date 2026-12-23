use super::*;
use exact_engine_api::ScrollPosition;
use unicode_segmentation::GraphemeCursor;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub(super) enum Hit {
    Control(Target),
    Row(Target, usize),
    Back(u64),
    /// A button in the title bar, for a client that cannot point at it.
    Tool(super::display::Tool),
    /// A message to read aloud, by its frame and its place in it.
    Said(u64, usize),
}

pub(super) struct Placed {
    pub index: usize,
    pub rect: Rect,
    /// The part of `rect` its ancestors let through.
    pub clip: Rect,
    /// What the ancestors let through, which text can reach beyond `rect`.
    pub within: Rect,
    /// The nearest ancestor that clips with rounded corners.
    pub round: Option<usize>,
    pub under: Option<usize>,
    /// How far its own content is scrolled.
    pub top: i32,
}

/// Selected text in one passive label, as byte offsets.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Selection {
    pub target: Target,
    pub range: (usize, usize),
}

impl Selection {
    pub fn ordered(&self) -> (usize, usize) {
        let (a, b) = self.range;
        (a.min(b), a.max(b))
    }
}

fn rows(c: &Control) -> Option<&Arc<exact_core_plan::lists::program::Rows>> {
    Some(&c.port.as_ref()?.program.as_ref()?.rows)
}

/// How two frames can show the same control without painting it again.
fn alike(a: &Control, b: &Control) -> bool {
    let photo = match (&a.photo, &b.photo) {
        (Some(a), Some(b)) => a.same(b),
        (None, None) => true,
        _ => false,
    };
    photo
        && a.kind == b.kind
        && (a.rect.w, a.rect.h, a.span) == (b.rect.w, b.rect.h, b.span)
        && a.title == b.title
        && a.runs == b.runs
        && a.background == b.background
        && a.inner == b.inner
        && a.enabled == b.enabled
        && a.palette == b.palette
        && (a.ink, a.font, a.style) == (b.ink, b.font, b.style)
        && (a.role == exact_scene::Role::Link) == (b.role == exact_scene::Role::Link)
        && a.meta == b.meta
        && match (rows(a), rows(b)) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        }
}

pub(super) struct Editor {
    pub target: Target,
    pub session: u64,
    pub sent: u64,
    pub value: String,
    pub cursor: usize,
    pub anchor: usize,
    pub scroll: std::cell::Cell<i32>,
    pub history: composition::History,
    pub compose: keyboard::Compose,
    pub mark: Option<composition::Mark>,
    pub reset: bool,
    pub caret: std::cell::Cell<Rect>,
}

impl Editor {
    pub(super) fn select(&mut self, anchor: usize, cursor: usize) -> bool {
        let changed = (self.anchor, self.cursor) != (anchor, cursor);
        self.compose.cancel();
        self.history.typing = false;
        self.anchor = anchor;
        self.cursor = cursor;
        changed
    }
}

fn extend_field(hit: Option<Hit>, field: Target, touch: bool, shift: bool) -> bool {
    shift && !touch && hit == Some(Hit::Control(field))
}

fn inside(r: Rect, x: f32, y: f32) -> bool {
    x >= r.x as f32 && y >= r.y as f32 && x < (r.x + r.w) as f32 && y < (r.y + r.h) as f32
}

const HOME: u32 = 0xff50;
const END: u32 = 0xff57;
const PAGE_UP: u32 = 0xff55;
const PAGE_DOWN: u32 = 0xff56;

fn page_rows(
    key: u32,
    top: i32,
    viewport: i32,
    height: i32,
    count: usize,
    focus: Option<usize>,
) -> Option<(i32, usize)> {
    let last = count.checked_sub(1)?;
    let max_top = (count as i32 * height - viewport).max(0);
    let span = (viewport / height - 1).max(1);
    let first = if viewport < height {
        (top / height) as usize
    } else {
        (top as usize).div_ceil(height as usize)
    };
    let from = focus
        .filter(|&i| {
            i < count && i as i32 * height >= top && (i as i32 + 1) * height <= top + viewport
        })
        .unwrap_or(first.min(last));
    let (row, offset) = match key {
        HOME => return Some((0, 0)),
        END => return Some((max_top, last)),
        PAGE_UP => (from.saturating_sub(span as usize), top - span * height),
        PAGE_DOWN => (
            (from + span as usize).min(last),
            top.saturating_add(span * height),
        ),
        _ => return None,
    };
    let y = row as i32 * height;
    let reveal = offset.clamp(y - (viewport - height).max(0), y);
    Some((reveal.clamp(0, max_top), row))
}

// matches_template admits a root followed by row and pressable pairs.
// Press and focus restoration use the same mapping in either direction.
fn mounted(controls: &[Control], owner: Target) -> impl Iterator<Item = (i32, Target)> + '_ {
    controls[1..]
        .chunks_exact(2)
        .filter(move |pair| pair[0].parent == Some(owner))
        .map(|pair| (pair[0].rect.y, pair[1].target))
}

pub(super) fn current_back(current: Option<u64>, visit: u64) -> bool {
    current == Some(visit)
}

/// A pointer's travel, in pixels or in detents of a wheel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Amount {
    Pixels(f32),
    Notches(f32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Aim {
    Text,
    Link,
    Other,
}

/// Clicks this close together select a word, then the whole label.
const CLICKS: Duration = Duration::from_millis(400);
/// How long a scroll indicator outlasts the scroll.
const LINGER: Duration = Duration::from_millis(900);

// The run of letters and digits around a byte, or the one character there.
fn word(text: &str, i: usize) -> (usize, usize) {
    let letter = |c: char| c.is_alphanumeric() || c == '_';
    let start = text[..i].trim_end_matches(letter).len();
    let end = text.len() - text[i..].trim_start_matches(letter).len();
    if start < end {
        return (start, end);
    }
    (i, i + text[i..].chars().next().map_or(0, char::len_utf8))
}

impl Control {
    pub(super) fn interactive(&self) -> bool {
        matches!(self.kind, Kind::Button | Kind::Field | Kind::Pressable)
    }
}

impl Model {
    pub fn accept(&mut self, mut frame: Frame) {
        // The only template the plan reader admits is a root list. Refuse
        // to extrapolate if mounted controls disagree with its bindings.
        if let Some((root, children)) = frame.controls.split_first_mut() {
            if let Some(port) = &mut root.port {
                port.program = port
                    .program
                    .take()
                    .filter(|data| scroll::surface::matches_template(root.target, data, children));
            }
        }
        let old = std::mem::replace(&mut self.frame, frame);
        let root = self.frame.controls.first();
        if root.is_some_and(|c| c.group && c.port.is_none()) {
            self.arrange();
            self.hold_page();
        }
        self.keep_art(&old.controls);
        let controls = &self.frame.controls;
        self.offsets
            .retain(|t, _| controls.iter().any(|c| c.target == *t && c.port.is_some()));
        let available = |target| controls.iter().find(|c| c.target == target && c.enabled);
        self.drafts.retain(|t, e| {
            let saved = (e.target, e.value.as_str());
            let pending = self.frame.edit < e.sent;
            (e.history.retained()
                || keep_draft(e.sent, self.frame.edit, self.suspended == Some(*t)))
                && available(*t).is_some_and(|c| {
                    c.kind == Kind::Field && resumable(saved, (c.target, &c.title), pending)
                })
        });
        self.suspended = self.suspended.filter(|t| self.drafts.contains_key(t));
        if let Some(edit) = self.editor.as_mut() {
            if let Some(c) = available(edit.target) {
                if self.frame.edit >= edit.sent && c.title != edit.value {
                    edit.compose.cancel();
                    edit.mark = None;
                    edit.reset = true;
                    edit.history = Default::default();
                    edit.value.clone_from(&c.title);
                    edit.cursor = c.title.len();
                    edit.anchor = edit.cursor;
                }
            } else {
                self.editor = None;
            }
        }
        let retained = |hit: &Hit| match hit {
            Hit::Control(t) => available(*t).is_some(),
            Hit::Row(..) => true,
            Hit::Back(visit) => current_back(self.frame.back, *visit),
            Hit::Tool(_) | Hit::Said(..) => true,
        };
        self.held = self.held.filter(retained);
        // A button that survives a change of page or tab keeps the keyboard.
        let focused = self.focused;
        self.focused = self.focused.and_then(|hit| match hit {
            Hit::Control(t) => controls
                .iter()
                .find(|c| {
                    (c.target.node, c.target.generation) == (t.node, t.generation)
                        && c.enabled
                        && (c.target == t || c.kind != Kind::Field)
                })
                .map(|c| Hit::Control(c.target)),
            hit => Some(hit).filter(retained),
        });
        for c in controls {
            let Some(port) = &c.port else { continue };
            let top = self.offsets.entry(c.target).or_default();
            *top = top.clamp(0., (port.extent.1 - c.rect.h).max(0) as f64);
            let previous = old
                .controls
                .iter()
                .find(|prev| prev.target == c.target)
                .and_then(|c| c.port.as_ref()?.program.as_ref());
            if let Some(previous) = previous {
                if port
                    .program
                    .as_ref()
                    .is_none_or(|now| !Arc::ptr_eq(&now.rows, &previous.rows))
                {
                    self.held = None;
                    self.pending = None;
                    let prior = self.focused;
                    if let Some(Hit::Row(owner, i)) = self
                        .focused
                        .filter(|h| matches!(h,Hit::Row(t,_) if *t==c.target))
                    {
                        // The caption and the index can both change. Only a button the
                        // worker kept through this update can inherit focus.
                        let confirmed =
                            self.handoff.take().and_then(|t| t.get().copied().flatten());
                        let previous_target = || {
                            let y = i as i32 * previous.height;
                            mounted(&old.controls, owner)
                                .find(|(top, _)| *top == y)
                                .map(|(_, t)| t)
                        };
                        self.focused = confirmed.or_else(previous_target).and_then(|t| {
                            let height = port.program.as_ref()?.height;
                            let (y, _) =
                                mounted(controls, owner).find(|(_, button)| *button == t)?;
                            Some(Hit::Row(owner, (y / height) as usize))
                        });
                    }
                    if let Some(bridge) = &mut self.bridge {
                        bridge.changed(c.target, prior, self.focused);
                    }
                }
            }
        }
        self.arrange();
        if let Some((t, i)) = self.pending.take() {
            self.row_press(t, i, false);
        }
        if let Some(Hit::Control(t)) = self.focused.filter(|_| self.focused != focused) {
            self.reveal(t);
        }
        self.follow_handlers();
    }
    /// A page taller than its window scrolls as a whole.
    fn hold_page(&mut self) {
        let (w, h) = (self.viewport.0 as i32, self.viewport.1 as i32);
        let free = |p: &&Placed| {
            self.lineage(p).skip(1).all(|p| {
                let c = &self.frame.controls[p.index];
                c.port.is_none() && c.inner.as_ref().is_none_or(|i| i.clip.is_none())
            })
        };
        let bottoms = self.placed.iter().filter(free);
        let bottom = bottoms.map(|p| p.rect.y + p.rect.h).max().unwrap_or(0);
        if bottom > h {
            let root = &mut self.frame.controls[0];
            root.rect.h = h - root.rect.y;
            root.port = Some(worker::Port {
                extent: (w, bottom),
                hide_bars: false,
                joins_press: false,
                quiet: None,
                rows: None,
                program: None,
                snap: Default::default(),
            });
        }
    }
    /// Move the focus and the scrolling where a handler asked.
    fn follow_handlers(&mut self) {
        use crate::host::Aimed;
        if let Some((field, e)) = self.frame.blur.take().zip(self.editor.as_ref()) {
            if (field.node, field.generation, field.serial)
                == (e.target.node, e.target.generation, e.session)
            {
                self.focus(None);
            }
        }
        for (node, aim) in std::mem::take(&mut self.frame.aim) {
            let mut controls = self.frame.controls.iter();
            let Some(c) = controls.find(|c| c.target.node == node) else {
                continue;
            };
            let (target, takes_focus) = (c.target, c.enabled && c.interactive());
            if takes_focus && matches!(aim, Aimed::Focus) {
                self.focus(Some(Hit::Control(target)));
            }
            self.reveal(target);
        }
    }
    // Shaped text and scaled pictures stay with a control that looks the same.
    fn keep_art(&mut self, old: &[Control]) {
        let controls = self.frame.controls.iter();
        let now: HashMap<_, _> = controls.map(|c| (c.target, c)).collect();
        let mut studio = self.studio.borrow_mut();
        for prior in old {
            if now.get(&prior.target).is_none_or(|c| !alike(prior, c)) {
                studio.kept.remove(&prior.target);
            }
        }
        studio.sources.retire();
        self.fields.borrow_mut().retain(|t, _| now.contains_key(t));
        self.selection = self.selection.filter(|s| {
            let prior = old.iter().find(|c| c.target == s.target);
            now.get(&s.target).map(|c| &c.title) == prior.map(|c| &c.title)
        });
    }
    /// Move the controls to where the last scroll left them.
    pub(super) fn settle(&mut self) {
        if self.moved {
            self.arrange();
        }
    }
    pub(super) fn arrange(&mut self) {
        self.moved = false;
        self.placed.clear();
        let mut parents = HashMap::new();
        let window = Rect::new(0, 0, self.viewport.0 as i32, self.viewport.1 as i32);
        for (index, c) in self.frame.controls.iter().enumerate() {
            let under = match c.parent {
                Some(t) => match parents.get(&t) {
                    Some(&at) => Some(at),
                    // A compiled list shows its rows itself.
                    None => continue,
                },
                None => None,
            };
            let (mut origin, mut within, mut round) = ((0, 0), window, None);
            if let Some(at) = under {
                let parent: &Placed = &self.placed[at];
                let owner = &self.frame.controls[parent.index];
                origin = (parent.rect.x, parent.rect.y - parent.top);
                (within, round) = (parent.within, parent.round);
                let edges = owner.inner.as_ref().and_then(|i| i.clip);
                if let Some(edges) = edges.or(owner.port.as_ref().map(|_| [0; 4])) {
                    within = within.intersect(parent.rect.inset(edges));
                    if owner.background.is_some_and(|p| {
                        p.top_left_x + p.top_right_x + p.bottom_right_x + p.bottom_left_x > 0.
                    }) {
                        round = Some(at);
                    }
                }
            }
            let mut rect = c.rect;
            rect.x += origin.0;
            rect.y += origin.1;
            if let Some(sticky) = &c.sticky {
                let port = parents.get(&sticky.owner).map(|&at| &self.placed[at]);
                let past = port.map_or(0, |p| p.top);
                let shift = past as f32 - sticky.top;
                rect.y += shift.clamp(0., sticky.travel).round() as i32;
            }
            if c.group && c.port.as_ref().is_none_or(|p| p.program.is_none()) {
                parents.insert(c.target, self.placed.len());
            }
            self.placed.push(Placed {
                index,
                rect,
                clip: rect.intersect(within),
                within,
                round,
                under,
                top: self.shown_top(c),
            });
        }
    }
    pub fn top(&self, t: Target) -> i32 {
        (self.offsets.get(&t).copied().unwrap_or(0.) + 1e-8) as i32
    }
    /// The offset on display. A list whose rows are still on their way waits
    /// at the last one it has.
    fn shown_top(&self, c: &Control) -> i32 {
        let Some(port) = &c.port else { return 0 };
        let top = self.top(c.target);
        match port.rows.filter(|_| port.program.is_none()) {
            Some((first, last)) => top.clamp(first, last.saturating_sub(c.rect.h).max(first)),
            None => top,
        }
    }
    pub(super) fn lineage<'a>(&'a self, p: &'a Placed) -> impl Iterator<Item = &'a Placed> {
        std::iter::successors(Some(p), |p| p.under.map(|i| &self.placed[i]))
    }
    // The topmost box takes a click for whichever control contains it.
    fn topmost(&self, x: f32, y: f32) -> Option<&Placed> {
        self.placed.iter().rev().find(|p| {
            let c = &self.frame.controls[p.index];
            inside(p.clip, x, y) && !c.passive && !c.meta.pointer_ignored
        })
    }
    fn pick(&self, x: f32, y: f32) -> Option<Hit> {
        for p in self.lineage(self.topmost(x, y)?) {
            let c = &self.frame.controls[p.index];
            if let Some(data) = c.port.as_ref().and_then(|port| port.program.as_ref()) {
                let i = ((y - p.rect.y as f32).floor() as i32 + p.top) / data.height;
                if i >= 0 && (i as usize) < data.rows.len() {
                    return Some(Hit::Row(c.target, i as usize));
                }
            }
            if c.interactive() {
                return c.enabled.then_some(Hit::Control(c.target));
            }
        }
        None
    }
    /// The label under the pointer, unless a click there means something else.
    pub(super) fn selectable(&self, x: f32, y: f32) -> Option<&Placed> {
        let p = self.topmost(x, y)?;
        let c = &self.frame.controls[p.index];
        let passive = || {
            self.lineage(p)
                .all(|p| !self.frame.controls[p.index].interactive())
        };
        (c.kind == Kind::Text && !c.title.is_empty() && passive()).then_some(p)
    }
    fn text_at(&self, target: Target, x: f32, y: f32) -> Option<usize> {
        let p = self.placement(target)?;
        let studio = self.studio.borrow();
        let caption = studio.kept.get(&target)?.caption.as_ref()?;
        let (x, y) = (x - p.rect.x as f32, y - p.rect.y as f32);
        Some(caption.hit(x.into(), y.into()))
    }
    /// Begin a selection at a click, or widen it on a repeated one.
    pub(super) fn start_selection(&mut self, x: f32, y: f32) {
        let (serial, count, at) = self.clicks;
        let near = (at.0 - x).abs() < 5. && (at.1 - y).abs() < 5.;
        let count = match serial {
            Some(t) if near && t.elapsed() < CLICKS => count % 3 + 1,
            _ => 1,
        };
        self.clicks = (Some(Instant::now()), count, (x, y));
        let next = self.selectable(x, y).and_then(|p| {
            let c = &self.frame.controls[p.index];
            let (target, text) = (c.target, &c.title);
            let i = self.text_at(target, x, y)?;
            let range = match count {
                1 => (i, i),
                2 => word(text, i),
                _ => (0, text.len()),
            };
            Some(Selection { target, range })
        });
        self.selecting = next.is_some() && count == 1;
        self.dirty |= next != self.selection;
        self.selection = next;
    }
    pub(super) fn extend_selection(&mut self, x: f32, y: f32) {
        if let Some(mut next) = self.selection.filter(|_| self.selecting) {
            if let Some(i) = self.text_at(next.target, x, y) {
                next.range.1 = i;
                self.dirty |= self.selection != Some(next);
                self.selection = Some(next);
            }
        }
    }
    pub(super) fn selected_text(&self) -> Option<&str> {
        let s = self.selection?;
        let c = self.frame.controls.iter().find(|c| c.target == s.target)?;
        let (a, b) = s.ordered();
        c.title.get(a..b).filter(|t| !t.is_empty())
    }
    fn row_press(&mut self, owner: Target, i: usize, request: bool) {
        let controls = &self.frame.controls;
        let Some(c) = controls.iter().find(|c| c.target == owner) else {
            return;
        };
        let Some(port) = &c.port else { return };
        let Some(data) = &port.program else { return };
        if i >= data.rows.len() {
            return;
        }
        let y = i as i32 * data.height;
        if let Some((_, button)) = mounted(controls, owner).find(|(top, _)| *top == y) {
            let _ = self.input.send(if data.live {
                Action::RowPress(button, data.clone())
            } else {
                Action::Press(button)
            });
        } else if request {
            let maximum = (port.extent.1 - c.rect.h).max(0) as f64;
            let offset = self.offsets[&owner];
            let pos = ScrollPosition { offset, maximum };
            if port.joins_press && data.live {
                let completion = Arc::default();
                let jump = worker::Jump {
                    owner,
                    positions: [None, Some(pos)],
                    data: data.clone(),
                    index: i,
                    key: None,
                    completion: Arc::clone(&completion),
                };
                self.handoff = Some(completion);
                let _ = self.input.send(Action::Jump(Box::new(jump)));
            } else {
                self.pending = Some((owner, i));
                let _ = self.input.send(Action::Scroll(owner, pos));
            }
        }
    }
    pub fn activate(&mut self, hit: Hit) {
        match hit {
            Hit::Back(visit) => {
                if current_back(self.frame.back, visit) {
                    let _ = self.input.send(Action::Back(visit));
                }
            }
            Hit::Tool(tool) => self.tool = Some(tool),
            Hit::Said(..) => {}
            Hit::Row(owner, i) => self.row_press(owner, i, true),
            Hit::Control(t) => {
                if let Some(e) = self.editor.as_ref().filter(|e| e.target == t) {
                    let _ = self.input.send(Action::Submit(t, e.session));
                } else {
                    let _ = self.input.send(Action::Press(t));
                }
            }
        }
    }
    pub fn window_focus(&mut self, active: bool) {
        if active == self.window_active {
            return;
        }
        self.window_active = active;
        if let Some(bridge) = &mut self.bridge {
            bridge.window_focus(active);
        }
        if !active {
            self.held = None;
            self.suspended = self.editor.as_ref().map(|e| e.target);
            self.change_focus(None);
        } else if let Some(t) = self.suspended {
            self.change_focus(Some(Hit::Control(t)));
            self.suspended = None;
        }
    }
    pub fn field_value<'a>(&'a self, c: &'a Control) -> &'a str {
        self.editor
            .as_ref()
            .filter(|e| e.target == c.target)
            .or_else(|| self.drafts.get(&c.target))
            .map_or(&c.title, |e| &e.value)
    }
    pub fn focus(&mut self, hit: Option<Hit>) {
        self.suspended = None;
        self.change_focus(hit);
    }
    fn change_focus(&mut self, hit: Option<Hit>) {
        if self.focused == hit {
            return;
        }
        if let Some(mut e) = self.editor.take() {
            let _ = self.input.send(Action::Editor(e.target, e.session, false));
            // Tab can return before the worker has seen the preceding keystroke.
            if e.history.retained()
                || keep_draft(e.sent, self.frame.edit, self.suspended == Some(e.target))
            {
                e.history.typing = false;
                e.compose = Default::default();
                e.mark = None;
                self.drafts.insert(e.target, e);
            }
        }
        self.handoff = None;
        self.passive_scroll = false;
        self.focused = hit;
        self.dirty = self.frame.size != (0, 0);
        let Some(Hit::Control(t)) = hit else { return };
        let field = |c: &&Control| c.target == t && c.kind == Kind::Field;
        let Some(c) = self.frame.controls.iter().find(field) else {
            return;
        };
        self.serial += 1;
        let _ = self.input.send(Action::Editor(t, self.serial, true));
        if let Some(mut saved) = self.drafts.remove(&t) {
            saved.session = self.serial;
            if self.suspended != Some(t) {
                let end = saved.value.len();
                saved.select(end, end);
                saved.scroll.set(0);
            }
            self.editor = Some(saved);
            return;
        }
        self.editor = Some(Editor {
            target: t,
            session: self.serial,
            sent: 0,
            cursor: c.title.len(),
            anchor: c.title.len(),
            scroll: Default::default(),
            value: c.title.clone(),
            history: Default::default(),
            compose: Default::default(),
            mark: None,
            reset: false,
            caret: Default::default(),
        });
    }
    pub fn thumb_rect(&self, p: &Placed) -> Option<Rect> {
        let c = &self.frame.controls[p.index];
        let port = c.port.as_ref()?;
        let r = p.rect;
        let h = port.extent.1;
        if port.hide_bars || h <= r.h || r.w < 12 || r.h < 2 {
            return None;
        }
        let thumb = (i64::from(r.h) * i64::from(r.h) / i64::from(h))
            .max(40)
            .min(i64::from(r.h - 1)) as i32;
        let y =
            (f64::from(r.h - thumb) * self.offsets[&c.target] / f64::from(h - r.h)).round() as i32;
        Some(Rect::new(r.x + r.w - 8, r.y + y, 6, thumb))
    }
    /// The indicator shows while its port scrolls or the pointer is beside it.
    pub(super) fn shown_bar(&self, p: &Placed) -> Option<Rect> {
        let target = self.frame.controls[p.index].target;
        self.bars.filter(|(owner, _)| *owner == target)?;
        self.thumb_rect(p)
    }
    fn show_bar(&mut self, target: Target) {
        let until = Instant::now() + LINGER;
        let fresh = self.bars.replace((target, until)).map(|(t, _)| t) != Some(target);
        self.dirty |= fresh;
    }
    /// Reveal the indicator of a port as the pointer nears its edge.
    pub(super) fn hover(&mut self, x: f32, y: f32) {
        self.enter(Some((x, y)));
        let near = self.placed.iter().rev().find(|p| {
            inside(p.clip, x, y)
                && x >= (p.rect.x + p.rect.w - 12) as f32
                && self.thumb_rect(p).is_some()
        });
        if let Some(target) = near.map(|p| self.frame.controls[p.index].target) {
            self.show_bar(target);
        }
    }
    /// Report the boxes the pointer entered and left since the last call.
    pub(super) fn enter(&mut self, at: Option<(f32, f32)>) {
        self.pointer = at;
        let mut next = Vec::new();
        if let Some(p) = at.and_then(|(x, y)| self.topmost(x, y)) {
            for p in self.lineage(p) {
                let c = &self.frame.controls[p.index];
                if c.meta.has_hover {
                    next.push(c.target);
                }
            }
        }
        for t in self.hovered.iter().filter(|t| !next.contains(t)) {
            let _ = self.input.send(Action::Hover(*t, false));
        }
        for t in next.iter().filter(|t| !self.hovered.contains(t)) {
            let _ = self.input.send(Action::Hover(*t, true));
        }
        self.hovered = next;
    }
    /// Whether the pointer at a point would edit or select text, or open a link.
    pub(super) fn aims(&self, x: f32, y: f32) -> Aim {
        let Some(Hit::Control(t)) = self.pick(x, y) else {
            let text = self.selectable(x, y).is_some();
            return if text { Aim::Text } else { Aim::Other };
        };
        let c = self.frame.controls.iter().find(|c| c.target == t).unwrap();
        match c.kind {
            Kind::Field => Aim::Text,
            _ if c.role == exact_scene::Role::Link => Aim::Link,
            _ => Aim::Other,
        }
    }
    /// Hide an indicator nobody is using.
    pub(super) fn expire_bar(&mut self) {
        if self.thumb.is_none() && self.bars.is_some_and(|(_, at)| Instant::now() >= at) {
            self.bars = None;
            self.dirty = true;
        }
    }
    fn placement(&self, target: Target) -> Option<&Placed> {
        self.placed
            .iter()
            .find(|p| self.frame.controls[p.index].target == target)
    }
    pub fn drag_thumb(&mut self, y: f32) {
        let Some((t, grab)) = self.thumb else { return };
        let Some(p) = self.placement(t) else { return };
        let Some(thumb) = self.thumb_rect(p) else {
            return;
        };
        let height = self.frame.controls[p.index].port.as_ref().unwrap().extent.1;
        let offset = (y - p.rect.y as f32 - grab) / (p.rect.h - thumb.h) as f32;
        self.scroll_to(t, f64::from(offset) * f64::from(height - p.rect.h));
    }
    pub fn press(&mut self, x: f32, y: f32, down: bool) {
        if !down {
            self.selecting = false;
            let held = self.held.take();
            if self.thumb.take().is_none() && self.editor.is_none() {
                if let Some(h) = held.filter(|&h| self.pick(x, y) == Some(h)) {
                    self.activate(h);
                }
            }
            return;
        }
        (self.fling, self.fingers) = Default::default();
        self.dirty |= std::mem::take(&mut self.keyboard_focus) && self.focused.is_some();
        for p in self.placed.iter().rev().filter(|p| inside(p.clip, x, y)) {
            if let Some(thumb) = self.shown_bar(p).filter(|r| x >= (r.x - 4) as f32) {
                let grab = if inside(thumb, x, y) {
                    y - thumb.y as f32
                } else {
                    thumb.h as f32 / 2.
                };
                self.thumb = Some((self.frame.controls[p.index].target, grab));
                self.held = None;
                self.drag_thumb(y);
                return;
            }
        }
        let hit = self.pick(x, y);
        self.held = hit;
        let was_dirty = self.dirty;
        let previous = self.focused;
        let extend = self.editor.as_ref().is_some_and(|e| {
            let shift = self.keyboard.as_ref().is_some_and(|map| map.shift());
            extend_field(hit, e.target, self.touch.is_some(), shift)
        });
        self.focus(hit);
        self.point_field(x, extend);
        self.start_selection(x, y);
        if matches!(hit, Some(Hit::Row(..))) && !matches!(previous, Some(Hit::Control(_))) {
            // Pointer focus in a compiled list has no focus ring. A duplicate
            // commit here would postpone a changed selection by one refresh.
            self.dirty = was_dirty;
            if previous != hit {
                self.publish_access(false);
            }
        }
    }
    pub(super) fn scroll_to(&mut self, t: Target, offset: f64) {
        let Some(c) = self.frame.controls.iter().find(|c| c.target == t) else {
            return;
        };
        let Some(port) = &c.port else { return };
        let maximum = (port.extent.1 - c.rect.h).max(0) as f64;
        let offset = offset.clamp(0., maximum);
        let from = self.top(t);
        if self.offsets.insert(t, offset) == Some(offset) {
            return;
        }
        self.held = None;
        self.pending = None;
        if !self.dirty || self.passive_scroll {
            self.passive_scroll = match (&port.program, self.focused) {
                (_, None) => true,
                (Some(data), Some(Hit::Row(owner, i))) if owner == t => {
                    data.stays_offscreen(i, from, self.top(t), c.rect.h)
                }
                _ => false,
            };
        }
        self.dirty = true;
        if port.program.is_none() {
            // The worker lays out a page without knowing the window holds it.
            if c.kind == Kind::Scroll {
                let pos = ScrollPosition { offset, maximum };
                let _ = self.input.send(Action::Scroll(t, pos));
            }
        }
        self.moved = true;
        self.show_bar(t);
    }
    /// Scroll the innermost port under the pointer that can still move.
    pub fn scroll_by(&mut self, x: f32, y: f32, amount: Amount) -> Option<Target> {
        let under = |p: &&Placed| {
            let c = &self.frame.controls[p.index];
            inside(p.clip, x, y) && (!c.passive || c.port.is_some()) && !c.meta.pointer_ignored
        };
        let top = self.placed.iter().rev().find(under)?;
        let (target, to) = self.lineage(top).find_map(|p| {
            let c = &self.frame.controls[p.index];
            let port = c.port.as_ref()?;
            let delta = match amount {
                Amount::Pixels(dy) => f64::from(dy),
                Amount::Notches(n) => f64::from(n) * f64::from(c.rect.h).powf(2. / 3.),
            };
            let from = self.offsets[&c.target];
            let end = f64::from((port.extent.1 - c.rect.h).max(0));
            let to = (from + delta).clamp(0., end);
            (to != from).then_some((c.target, to))
        })?;
        self.scroll_to(target, to);
        Some(target)
    }
    fn page(&mut self, key: u32) {
        let moves = |p: &&Placed| {
            let c = &self.frame.controls[p.index];
            let port = c.port.as_ref();
            !p.clip.is_empty() && c.enabled && port.is_some_and(|port| port.extent.1 > c.rect.h)
        };
        let focused = match self.focused {
            Some(Hit::Control(t)) => self.placement(t),
            _ => None,
        };
        let around = focused.and_then(|p| self.lineage(p).find(moves));
        let largest = || {
            let area = |p: &&Placed| i64::from(p.clip.w) * i64::from(p.clip.h);
            self.placed.iter().filter(moves).max_by_key(area)
        };
        let Some(p) = around.or_else(largest) else {
            return;
        };
        let c = &self.frame.controls[p.index];
        let (t, port) = (c.target, c.port.as_ref().unwrap());
        let top = self.top(t);
        if let Some(data) = &port.program {
            let focus = match self.focused {
                Some(Hit::Row(owner, i)) if owner == t => Some(i),
                _ => None,
            };
            let len = data.rows.len();
            if let Some((y, i)) = page_rows(key, top, c.rect.h, data.height, len, focus) {
                self.held = None;
                self.dirty |= !self.keyboard_focus;
                self.keyboard_focus = true;
                self.scroll_to(t, y.into());
                self.focus(Some(Hit::Row(t, i)));
            }
        } else {
            // Ordinary lists use the same line height as the display font.
            let step = (c.rect.h - LINE_HEIGHT).max(LINE_HEIGHT);
            let y = match key {
                HOME => 0,
                END => port.extent.1,
                PAGE_UP => top - step,
                _ => top.saturating_add(step),
            };
            self.scroll_to(t, y.into());
        }
    }
    fn step(&mut self, reverse: bool) {
        self.keyboard_focus = true;
        let program = self
            .frame
            .controls
            .iter()
            .find_map(|c| Some((c.target, c.rect.h, c.port.as_ref()?.program.as_ref()?)));
        if let Some((t, height, data)) = program {
            let count = data.rows.len();
            if count == 0 {
                return;
            }
            let i = match self.focused {
                Some(Hit::Row(_, i)) if reverse => (i + count - 1) % count,
                Some(Hit::Row(_, i)) => (i + 1) % count,
                _ if reverse => count - 1,
                _ => 0,
            };
            let y = i as i32 * data.height;
            let top = self.top(t).clamp((y + data.height - height).min(y), y);
            self.scroll_to(t, top as f64);
            self.focus(Some(Hit::Row(t, i)));
            return;
        }
        // A pinned box paints late and keeps its place in the page.
        let mut placed: Vec<_> = self.placed.iter().map(|p| p.index).collect();
        placed.sort_unstable();
        let items: Vec<_> = placed
            .into_iter()
            .map(|i| &self.frame.controls[i])
            .filter(|c| c.enabled && !c.passive && c.interactive())
            .map(|c| Hit::Control(c.target))
            .chain(self.back_button())
            .collect();
        let n = items.len();
        if n == 0 {
            return;
        }
        let i = items.iter().position(|h| Some(*h) == self.focused);
        let next = if reverse {
            (i.unwrap_or(0) + n - 1) % n
        } else {
            i.map_or(0, |j| (j + 1) % n)
        };
        self.focus(Some(items[next]));
        if let Hit::Control(target) = items[next] {
            self.reveal(target);
        }
    }
    /// Move to the next of the tabs or radio buttons beside the focused one.
    fn choose_beside(&mut self, forward: bool) -> bool {
        use exact_scene::Role::{Radio, Tab};
        let controls = &self.frame.controls;
        let focused = controls
            .iter()
            .find(|c| self.focused == Some(Hit::Control(c.target)))
            .filter(|c| c.parent.is_some() && matches!(c.role, Radio | Tab));
        let Some(now) = focused else { return false };
        let beside = |c: &&Control| c.parent == now.parent && c.role == now.role && c.enabled;
        let group: Vec<_> = controls.iter().filter(beside).map(|c| c.target).collect();
        let at = group.iter().position(|t| *t == now.target).unwrap_or(0);
        let step = if forward { 1 } else { group.len() - 1 };
        let next = Hit::Control(group[(at + step) % group.len()]);
        self.keyboard_focus = true;
        self.focus(Some(next));
        if let Hit::Control(target) = next {
            self.reveal(target);
        }
        self.activate(next);
        true
    }
    // A Tab into an overscan row must expose it and ask the worker
    // for the next window before traversal reaches the last mount.
    fn reveal(&mut self, target: Target) {
        self.settle();
        let Some(p) = self.placement(target) else {
            return;
        };
        let around = self
            .lineage(p)
            .skip(1)
            .map(|p| &self.frame.controls[p.index]);
        let ports = around.filter(|c| c.port.is_some()).map(|c| c.target);
        for port in ports.collect::<Vec<_>>() {
            let ends = self.placement(target).zip(self.placement(port));
            let Some((field, p)) = ends else { return };
            let (y, view, shown) = (field.rect.y, p.rect, p.top);
            // Keep clear of a heading pinned over this part of the content.
            let top = y - view.y + shown;
            let pinned = self.placed.iter().filter_map(|h| {
                let sticky = self.frame.controls[h.index].sticky.as_ref();
                let sticky = sticky.filter(|s| s.owner == port)?;
                let past = (top - h.rect.h) as f32 - sticky.top;
                let across =
                    h.rect.x < field.rect.x + field.rect.w && field.rect.x < h.rect.x + h.rect.w;
                (across && past >= 0. && past < sticky.travel).then_some(h.rect.h)
            });
            let start = view.y + pinned.max().unwrap_or(0);
            let below = y + field.rect.h - view.y - view.h;
            let dy = (y - start).min(below.max(0));
            if dy != 0 {
                self.scroll_to(port, f64::from(shown + dy));
                self.settle();
            }
        }
    }
    pub fn key(&mut self, code: u32, repeat: bool) {
        if let Some(map) = &self.keyboard {
            self.stroke(map.translate(code), map.modifiers(), repeat);
        }
    }
    pub(super) fn stroke(&mut self, k: keyboard::Key, held: u32, repeat: bool) {
        if k.reserved {
            if let Some(e) = &mut self.editor {
                e.compose.cancel();
            }
            if k.symbol == 0xff51
                && held == keyboard::ALT
                && !repeat
                && self.editor.as_ref().is_none_or(|e| e.mark.is_none())
            {
                if let Some(hit) = self.back_button() {
                    self.activate(hit);
                }
            }
            return;
        }
        if let Some(redo) = history_key(k.symbol, held) {
            if let Some(e) = self.editor.as_mut().filter(|e| e.mark.is_none()) {
                e.compose.cancel();
                if e.replay(redo) {
                    self.send_edit();
                }
            }
            return;
        }
        if let Some(e) = self.editor.as_mut().filter(|e| e.mark.is_some()) {
            if matches!(k.symbol, 0xff0d | 0xff8d) {
                return;
            }
            if k.text.is_some() || matches!(k.symbol, 0xff08 | 0xffff | 0xff50..=0xff57 | 0xff1b) {
                self.dirty |= e.cancel_mark();
                if k.symbol == 0xff1b {
                    return;
                }
            }
        }
        if let Some(e) = self.editor.as_mut().filter(|e| e.mark.is_none()) {
            if k.control {
                e.compose.cancel();
            } else if let Some(text) = e.compose.feed(&k) {
                if !text.is_empty() {
                    self.commit_text((0, 0), Some(&text));
                }
                return;
            }
        }
        match k.symbol {
            HOME | END | PAGE_UP | PAGE_DOWN if self.editor.is_none() && !k.control && !k.shift => {
                return self.page(k.symbol);
            }
            0xff51..=0xff54
                if self.editor.is_none()
                    && !k.control
                    && !k.shift
                    && self.choose_beside(k.symbol >= 0xff53) => {}
            0xff09 | 0xfe20 => return self.step(k.shift || k.symbol == 0xfe20),
            0xff0d | 0xff8d | 0x20 if k.symbol != 0x20 || self.editor.is_none() => {
                if let Some(h) = self.focused {
                    self.activate(h)
                }
                return;
            }
            0xff52 | 0xff54 if self.editor.is_none() => return self.step(k.symbol == 0xff52),
            0xff1b => return self.focus(None),
            _ => {}
        }
        let Some(e) = &mut self.editor else { return };
        let (anchor, cursor) = match k.symbol {
            65 | 97 if k.control => (0, e.value.len()),
            HOME | END => {
                let to = if k.symbol == HOME { 0 } else { e.value.len() };
                (if k.shift { e.anchor } else { to }, to)
            }
            0xff51 | 0xff53 | 0xff08 | 0xffff => {
                let fields = self.fields.borrow();
                let line = fields.get(&e.target).map(|f| &f.layout);
                key_range(
                    &e.value, e.anchor, e.cursor, k.symbol, k.shift, k.control, line,
                )
            }
            _ => {
                if let Some(ch) = k.text.filter(|_| !k.control) {
                    e.replace(
                        (0, 0),
                        Some(ch.encode_utf8(&mut [0; 4])),
                        Some((e.anchor, e.cursor)),
                    );
                    self.send_edit();
                }
                return;
            }
        };
        if matches!(k.symbol, 0xff08 | 0xffff) && anchor != cursor {
            e.replace((0, 0), Some(""), Some((anchor, cursor)));
            self.send_edit();
        } else {
            self.dirty |= e.select(anchor, cursor);
        }
    }
    pub fn send_edit(&mut self) {
        let Some(e) = &mut self.editor else { return };
        self.serial += 1;
        self.dirty = true;
        e.sent = self.serial;
        let _ = self
            .input
            .send(Action::Edit(e.target, e.sent, e.value.clone()));
    }
}

fn history_key(symbol: u32, modifiers: u32) -> Option<bool> {
    use keyboard::{CONTROL, SHIFT};
    match char::from_u32(symbol)?.to_ascii_lowercase() {
        'z' if modifiers == CONTROL => Some(false),
        'z' if modifiers == CONTROL | SHIFT => Some(true),
        'y' if modifiers == CONTROL => Some(true),
        _ => None,
    }
}

// A word step first crosses separators, then one run of letters and
// numbers. Inspect only the clusters between the caret and the stop.
fn advance(value: &str, point: &mut GraphemeCursor, left: bool, word: bool) -> usize {
    let mut in_word = false;
    loop {
        let edge = point.cur_cursor();
        let step = if left {
            point.prev_boundary(value, 0)
        } else {
            point.next_boundary(value, 0)
        };
        let Some(i) = step.expect("whole text") else {
            break edge;
        };
        if !word {
            break i;
        }
        let cluster = &value[i.min(edge)..i.max(edge)];
        if cluster.chars().any(char::is_alphanumeric) {
            in_word = true;
        } else if in_word {
            break edge;
        }
    }
}

// Keep the original string intact for grapheme and word boundaries.
pub(super) fn word_starts(value: &str, mut chars: usize) -> Vec<usize> {
    let mut starts = Vec::new();
    let mut end = value.len();
    while end != 0 {
        let mut point = GraphemeCursor::new(end, value.len(), true);
        let start = advance(value, &mut point, true, true);
        if start == 0 {
            break;
        }
        chars -= value[start..end].chars().count();
        starts.push(chars);
        end = start;
    }
    starts
}

// An input method or an assistive client can place the caret inside a
// cluster. Honor explicit selections but never split a cluster to erase it.
fn key_range(
    value: &str,
    anchor: usize,
    cursor: usize,
    key: u32,
    shift: bool,
    control: bool,
    line: Option<&pango::Layout>,
) -> (usize, usize) {
    let delete = matches!(key, 0xff08 | 0xffff);
    let left = matches!(key, 0xff51 | 0xff08);
    let mut point = GraphemeCursor::new(cursor, value.len(), true);
    if let Some(line) = line.filter(|_| !delete && !control && !value.is_ascii()) {
        // A key can arrive before paint catches up. Preserve the displayed
        // layout for pointer hits while shaping the current value separately.
        let current;
        let line = if line.text().as_str() == value {
            line
        } else {
            current = pango::Layout::new(&line.context());
            current.set_single_paragraph_mode(true);
            current.set_text(value);
            &current
        };
        if !shift && anchor != cursor {
            let x = |i| line.cursor_pos(i as i32).0.x();
            let to = if (x(anchor) < x(cursor)) == left {
                anchor
            } else {
                cursor
            };
            return (to, to);
        }
        let direction = if left { -1 } else { 1 };
        let (i, tail) = line.move_cursor_visually(true, cursor as i32, 0, direction);
        // Going past either edge leaves the caret there. An older shaper
        // may expose a stop inside a cluster. Keep the text boundary then.
        let to = paint::cursor_byte(value, i, tail).unwrap_or(cursor);
        point.set_cursor(to);
        if point.is_boundary(value, 0).expect("whole text") {
            return (if shift { anchor } else { to }, to);
        }
        point.set_cursor(cursor);
    }
    let rtl = !delete && pango::find_base_dir(value) == pango::Direction::Rtl;
    let left = left ^ rtl;
    if anchor != cursor {
        if delete {
            return (anchor, cursor);
        }
        if !shift {
            let edge = if left {
                anchor.min(cursor)
            } else {
                anchor.max(cursor)
            };
            return (edge, edge);
        }
    }
    if (delete || control) && !point.is_boundary(value, 0).expect("whole text") {
        let before = advance(value, &mut point, true, false);
        let after = advance(value, &mut point, false, false);
        if delete {
            return (before, after);
        }
        point.set_cursor(if left { after } else { before });
    }
    let to = advance(value, &mut point, left, control);
    if delete {
        (cursor.min(to), cursor.max(to))
    } else {
        (if shift { anchor } else { to }, to)
    }
}

fn keep_draft(sent: u64, edit: u64, suspended: bool) -> bool {
    suspended || edit < sent
}

// A frame that predates the last edit cannot invalidate its value.
fn resumable(saved: (Target, &str), current: (Target, &str), pending: bool) -> bool {
    saved.0 == current.0 && (pending || saved.1 == current.1)
}

#[cfg(test)]
#[path = "interaction_tests.rs"]
mod tests;
