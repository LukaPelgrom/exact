use super::*;
use exact_engine_api::ScrollPosition;
use unicode_segmentation::GraphemeCursor;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub(super) enum Hit {
    Control(Target),
    Row(Target, usize),
    #[cfg(feature = "wayland-routes")]
    Back(u64),
}

pub(super) struct Placed {
    pub index: usize,
    pub rect: Rect,
    pub clip: Rect,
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

#[cfg(feature = "wayland-routes")]
pub(super) fn current_back(current: Option<u64>, visit: u64) -> bool {
    current == Some(visit)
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
        let controls = &self.frame.controls;
        self.offsets
            .retain(|t, _| controls.iter().any(|c| c.target == *t && c.port.is_some()));
        let available = |target| {
            controls
                .iter()
                .find(|c| c.target == target && c.enabled && !c.hidden)
        };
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
            #[cfg(feature = "wayland-routes")]
            Hit::Back(visit) => current_back(self.frame.back, *visit),
        };
        self.focused = self.focused.filter(retained);
        self.held = self.held.filter(retained);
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
    }
    fn arrange(&mut self) {
        self.placed.clear();
        let mut parents = HashMap::new();
        let (w, h) = self.viewport;
        for (index, c) in self.frame.controls.iter().enumerate() {
            if c.hidden {
                continue;
            }
            let (x, y, clip) = if let Some(t) = c.parent {
                let Some(&pos) = parents.get(&t) else {
                    continue;
                };
                pos
            } else {
                let y = self.bar_height();
                (0, y, Rect::new(0, y, w as i32, h as i32 - y))
            };
            let mut r = c.rect;
            r.x += x;
            r.y += y;
            let clip = r.intersect(clip);
            if c.group && c.port.as_ref().is_none_or(|p| p.program.is_none()) {
                let top = self.offsets.get(&c.target).copied().unwrap_or(0.).round() as i32;
                parents.insert(c.target, (r.x, r.y - top, clip));
            }
            self.placed.push(Placed {
                index,
                rect: r,
                clip,
            });
        }
    }
    pub fn top(&self, t: Target) -> i32 {
        (self.offsets.get(&t).copied().unwrap_or(0.) + 1e-8) as i32
    }
    fn pick(&self, x: f32, y: f32) -> Option<Hit> {
        if let Some((hit, rect)) = self.back_button() {
            if inside(rect, x, y) {
                return Some(hit);
            }
        }
        for p in self.placed.iter().rev() {
            let c = &self.frame.controls[p.index];
            if !inside(p.clip, x, y) || !c.enabled || c.passive {
                continue;
            }
            if let Some(data) = c.port.as_ref().and_then(|port| port.program.as_ref()) {
                let i = ((y - p.rect.y as f32).floor() as i32 + self.top(c.target)) / data.height;
                if i >= 0 && (i as usize) < data.rows.len() {
                    return Some(Hit::Row(c.target, i as usize));
                }
            }
            if c.interactive() {
                return Some(Hit::Control(c.target));
            }
        }
        None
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
            #[cfg(feature = "wayland-routes")]
            Hit::Back(visit) => {
                if current_back(self.frame.back, visit) {
                    let _ = self.input.send(Action::Back(visit));
                }
            }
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
        if port.hide_bars || h <= r.h || r.w < 5 || r.h < 2 {
            return None;
        }
        let thumb = (i64::from(r.h) * i64::from(r.h) / i64::from(h))
            .max(40)
            .min(i64::from(r.h - 1)) as i32;
        let y =
            (f64::from(r.h - thumb) * self.offsets[&c.target] / f64::from(h - r.h)).round() as i32;
        Some(Rect::new(r.x + r.w - 5, r.y + y, 5, thumb))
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
            let held = self.held.take();
            if self.thumb.take().is_none() && self.editor.is_none() {
                if let Some(h) = held.filter(|&h| self.pick(x, y) == Some(h)) {
                    self.activate(h);
                }
            }
            return;
        }
        self.dirty |= std::mem::take(&mut self.keyboard_focus) && self.focused.is_some();
        for p in self.placed.iter().rev().filter(|p| inside(p.clip, x, y)) {
            if let Some(thumb) = self.thumb_rect(p).filter(|r| x >= r.x as f32) {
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
        if matches!(hit, Some(Hit::Row(..))) && !matches!(previous, Some(Hit::Control(_))) {
            // Pointer focus in a compiled list has no focus ring. A duplicate
            // commit here would postpone a changed selection by one refresh.
            self.dirty = was_dirty;
            if previous != hit {
                self.publish_access(false);
            }
        }
    }
    fn scroll_to(&mut self, t: Target, offset: f64) {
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
                (Some(_), None) => true,
                (Some(data), Some(Hit::Row(owner, i))) if owner == t => {
                    data.stays_offscreen(i, from, self.top(t), c.rect.h)
                }
                _ => false,
            };
        }
        self.dirty = true;
        if port.program.is_none() {
            let pos = ScrollPosition { offset, maximum };
            let _ = self.input.send(Action::Scroll(t, pos));
            self.arrange();
        }
    }
    pub fn scroll_by(&mut self, x: f32, y: f32, dy: f32, pixels: bool) {
        for p in self.placed.iter().rev() {
            let c = &self.frame.controls[p.index];
            if c.port.is_some() && inside(p.clip, x, y) {
                let delta = if pixels {
                    dy as f64
                } else {
                    dy as f64 / 15. * (c.rect.h as f64).powf(2. / 3.)
                };
                self.scroll_to(c.target, self.offsets[&c.target] + delta);
                break;
            }
        }
    }
    fn page(&mut self, key: u32) {
        let mut ports = self.placed.iter().filter_map(|p| {
            let c = &self.frame.controls[p.index];
            (!p.clip.is_empty() && c.enabled).then_some((c, c.port.as_ref()?))
        });
        let (Some((c, port)), None) = (ports.next(), ports.next()) else {
            return;
        };
        let t = c.target;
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
        let items: Vec<_> = self
            .placed
            .iter()
            .filter_map(|p| {
                let c = &self.frame.controls[p.index];
                (c.enabled && !c.passive && c.interactive()).then_some(Hit::Control(c.target))
            })
            .chain(self.back_button().map(|(hit, _)| hit))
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
    // A Tab into an overscan row must expose it and ask the worker
    // for the next window before traversal reaches the last mount.
    fn reveal(&mut self, target: Target) {
        let parent = |p: &Placed| self.placement(self.frame.controls[p.index].parent?);
        let Some(field) = self.placement(target) else {
            return;
        };
        let mut parents = std::iter::successors(parent(field), |p| parent(p));
        if let Some(p) = parents.find(|p| self.frame.controls[p.index].port.is_some()) {
            let t = self.frame.controls[p.index].target;
            let dy = if field.rect.y < p.clip.y {
                field.rect.y - p.clip.y
            } else {
                (field.rect.y + field.rect.h - p.clip.y - p.clip.h).max(0)
            };
            if dy != 0 {
                self.scroll_to(t, self.offsets[&t] + f64::from(dy));
            }
        }
    }
    pub fn key(&mut self, code: u32, _repeat: bool) {
        let Some(map) = &self.keyboard else { return };
        let k = map.translate(code);
        if k.reserved {
            if let Some(e) = &mut self.editor {
                e.compose.cancel();
            }
            #[cfg(feature = "wayland-routes")]
            if self.routed
                && k.symbol == 0xff51
                && map.modifiers() == keyboard::ALT
                && !_repeat
                && self.editor.as_ref().is_none_or(|e| e.mark.is_none())
            {
                if let Some((hit, _)) = self.back_button() {
                    self.activate(hit);
                }
            }
            return;
        }
        if let Some(redo) = history_key(k.symbol, map.modifiers()) {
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
