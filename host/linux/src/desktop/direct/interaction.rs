use super::*;
use exact_engine_api::ScrollPosition;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub(super) enum Hit {
    Control(Target),
    Row(Target, usize),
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
}

fn inside(r: Rect, x: f32, y: f32) -> bool {
    x >= r.x as f32 && y >= r.y as f32 && x < (r.x + r.w) as f32 && y < (r.y + r.h) as f32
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
        if let Some(edit) = self.editor.as_mut() {
            if let Some(c) = controls
                .iter()
                .find(|c| c.target == edit.target && !c.hidden && c.enabled)
            {
                if self.frame.edit >= edit.sent && c.title != edit.value {
                    edit.value.clone_from(&c.title);
                    edit.cursor = c.title.len();
                    edit.anchor = edit.cursor;
                }
            } else {
                self.editor = None;
            }
        }
        if let Some(Hit::Control(t)) = self.focused {
            if !controls
                .iter()
                .any(|c| c.target == t && c.enabled && !c.hidden)
            {
                self.focused = None;
            }
        }
        if let Some(Hit::Control(t)) = self.held {
            if !controls
                .iter()
                .any(|c| c.target == t && c.enabled && !c.hidden)
            {
                self.held = None;
            }
        }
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
                            let row = old
                                .controls
                                .iter()
                                .find(|r| r.parent == Some(owner) && r.rect.y == y)?;
                            Some(
                                old.controls
                                    .iter()
                                    .find(|b| {
                                        b.parent == Some(row.target) && b.kind == Kind::Pressable
                                    })?
                                    .target,
                            )
                        };
                        self.focused = confirmed.or_else(previous_target).and_then(|t| {
                            let button = controls
                                .iter()
                                .find(|b| b.target == t && b.enabled && !b.hidden)?;
                            let row = controls.iter().find(|r| {
                                Some(r.target) == button.parent && r.parent == Some(owner)
                            })?;
                            Some(Hit::Row(
                                owner,
                                (row.rect.y / port.program.as_ref()?.height) as usize,
                            ))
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
                (0, 0, Rect::new(0, 0, w as i32, h as i32))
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
            if matches!(c.kind, Kind::Field | Kind::Button | Kind::Pressable) {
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
        let row = controls
            .iter()
            .find(|r| r.parent == Some(owner) && r.rect.y == y);
        let button = row.and_then(|row| {
            controls.iter().find(|c| {
                c.parent == Some(row.target)
                    && c.enabled
                    && !c.hidden
                    && matches!(c.kind, Kind::Button | Kind::Pressable)
            })
        });
        if let Some(button) = button {
            let _ = self.input.send(if data.live {
                Action::RowPress(button.target, data.clone())
            } else {
                Action::Press(button.target)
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
    pub fn focus(&mut self, hit: Option<Hit>) {
        if self.focused == hit {
            return;
        }
        if let Some(e) = self.editor.take() {
            let _ = self.input.send(Action::Editor(e.target, e.session, false));
        }
        self.handoff = None;
        self.focused = hit;
        self.dirty = self.frame.size != (0, 0);
        if let Some(Hit::Control(t)) = hit {
            if let Some(c) = self
                .frame
                .controls
                .iter()
                .find(|c| c.target == t && c.kind == Kind::Field)
            {
                self.serial += 1;
                let _ = self.input.send(Action::Editor(t, self.serial, true));
                let cursor = c.title.len();
                self.editor = Some(Editor {
                    target: t,
                    session: self.serial,
                    sent: 0,
                    value: c.title.clone(),
                    cursor,
                    anchor: cursor,
                });
            }
        }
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
    pub fn drag_thumb(&mut self, y: f32) {
        let Some((t, grab)) = self.thumb else { return };
        let Some(p) = self
            .placed
            .iter()
            .find(|p| self.frame.controls[p.index].target == t)
        else {
            return;
        };
        let Some(thumb) = self.thumb_rect(p) else {
            return;
        };
        let height = self.frame.controls[p.index].port.as_ref().unwrap().extent.1;
        let offset = (y - p.rect.y as f32 - grab) / (p.rect.h - thumb.h) as f32;
        self.scroll_to(t, f64::from(offset) * f64::from(height - p.rect.h));
    }
    pub fn press(&mut self, x: f32, y: f32, down: bool) {
        if !down && self.thumb.take().is_some() {
            return;
        }
        if down {
            let old_ring = self.keyboard_focus;
            self.keyboard_focus = false;
            self.dirty |= old_ring && self.focused.is_some();
            for p in self.placed.iter().rev() {
                if let Some(thumb) = self.thumb_rect(p) {
                    if inside(p.clip, x, y) && x >= thumb.x as f32 {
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
            }
        }
        let hit = self.pick(x, y);
        if down {
            self.held = hit;
            let was_dirty = self.dirty;
            let previous = self.focused;
            self.focus(hit);
            if matches!(hit, Some(Hit::Row(..))) && !matches!(previous, Some(Hit::Control(_))) {
                // Pointer focus in a compiled list has no focus ring. A duplicate
                // commit here would postpone a changed selection by one refresh.
                self.dirty = was_dirty;
                if previous != hit {
                    self.publish_access();
                }
            }
        } else if let Some(h) = self.held.take().filter(|h| Some(*h) == hit) {
            if self.editor.is_none() {
                self.activate(h);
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
        if self.offsets.insert(t, offset) == Some(offset) {
            return;
        }
        self.held = None;
        self.pending = None;
        self.dirty = true;
        if port.program.is_none() {
            let _ = self
                .input
                .send(Action::Scroll(t, ScrollPosition { offset, maximum }));
            self.arrange();
        }
    }
    pub fn wheel(&mut self, x: f32, y: f32, dy: f32) {
        for p in self.placed.iter().rev() {
            let c = &self.frame.controls[p.index];
            if c.port.is_some() && inside(p.clip, x, y) {
                let top =
                    self.offsets[&c.target] + dy as f64 / 15. * (c.rect.h as f64).powf(2. / 3.);
                self.scroll_to(c.target, top);
                break;
            }
        }
    }
    fn step(&mut self, reverse: bool) {
        self.keyboard_focus = true;
        if let Some(c) = self
            .frame
            .controls
            .iter()
            .find(|c| c.port.as_ref().is_some_and(|p| p.program.is_some()))
        {
            let t = c.target;
            let data = c.port.as_ref().unwrap().program.as_ref().unwrap();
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
            let top = self.top(t).clamp((y + data.height - c.rect.h).min(y), y);
            self.scroll_to(t, top as f64);
            self.focus(Some(Hit::Row(t, i)));
            return;
        }
        let items: Vec<_> = self
            .placed
            .iter()
            .filter_map(|p| {
                let c = &self.frame.controls[p.index];
                (c.enabled
                    && !c.passive
                    && matches!(c.kind, Kind::Button | Kind::Field | Kind::Pressable))
                .then_some(Hit::Control(c.target))
            })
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
        let controls = &self.frame.controls;
        let Some(p) = self
            .placed
            .iter()
            .find(|p| controls[p.index].target == target)
        else {
            return;
        };
        let field = p.rect;
        let mut parent = controls[p.index].parent;
        while let Some(t) = parent {
            let Some(container) = self.placed.iter().find(|q| controls[q.index].target == t) else {
                return;
            };
            let owner = &controls[container.index];
            if owner.port.is_some() {
                let visible = container.clip;
                let dy = if field.y < visible.y {
                    field.y - visible.y
                } else {
                    (field.y + field.h - visible.y - visible.h).max(0)
                };
                if dy != 0 {
                    self.scroll_to(t, self.offsets[&t] + f64::from(dy));
                }
                return;
            }
            parent = owner.parent;
        }
    }
    pub fn key(&mut self, code: u32) {
        let Some(map) = &self.keyboard else { return };
        let k = map.translate(code);
        match k.symbol {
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
        let previous = e.value[..e.cursor]
            .char_indices()
            .next_back()
            .map_or(0, |(i, _)| i);
        let next = e.value[e.cursor..]
            .chars()
            .next()
            .map_or(e.cursor, |c| e.cursor + c.len_utf8());
        self.dirty = true;
        match k.symbol {
            65 | 97 if k.control => {
                e.anchor = 0;
                e.cursor = e.value.len();
                return;
            }
            0xff51 | 0xff53 | 0xff50 | 0xff57 => {
                e.cursor = match k.symbol {
                    0xff51 => previous,
                    0xff53 => next,
                    0xff50 => 0,
                    _ => e.value.len(),
                };
                if !k.shift {
                    e.anchor = e.cursor
                }
                return;
            }
            0xff08 | 0xffff => {
                if e.cursor == e.anchor {
                    e.anchor = if k.symbol == 0xff08 { previous } else { next }
                }
            }
            _ if k.control || k.text.is_none() => return,
            _ => {}
        }
        let left = e.anchor.min(e.cursor);
        e.value.replace_range(left..e.anchor.max(e.cursor), "");
        e.cursor = left;
        if let Some(ch) = k.text {
            e.value.insert(left, ch);
            e.cursor += ch.len_utf8();
        }
        e.anchor = e.cursor;
        self.serial += 1;
        e.sent = self.serial;
        let _ = self
            .input
            .send(Action::Edit(e.target, e.sent, e.value.clone()));
    }
}
