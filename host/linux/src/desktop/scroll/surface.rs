//! Paint simple rows in the scroll layer. Keep the mounted identities independent
//! of the layouts used to draw the current viewport.
use super::*;
use exact_scene::Role;

use exact_core_plan::lists::program::Snapshot;
use std::sync::Arc;

struct Batch {
    program: Option<Snapshot>,
    controls: std::vec::IntoIter<Control>,
    input: Sender<Action>,
    axis: Adjustment,
}

impl Batch {
    fn shares_rows(&self, data: &Snapshot) -> bool {
        self.program
            .as_ref()
            .is_some_and(|p| Arc::ptr_eq(&p.rows, &data.rows))
    }

    fn pair_at(&self, y: i32) -> Option<&[Control]> {
        let rows = self.controls.as_slice();
        let first = rows.first()?.rect;
        let n = usize::try_from((y - first.y) / first.h).ok()?;
        rows.get(n * 2..n * 2 + 2)
    }

    fn covers_view(&self) -> bool {
        let rows = self.controls.as_slice();
        let top = self.axis.value();
        let last = rows[rows.len() - 2].rect;
        f64::from(rows[0].rect.y) <= top
            && f64::from(last.y + last.h) >= (top + self.axis.page_size()).min(self.axis.upper())
    }

    fn report(&self, layer: &Layer) {
        if let Some(owner) = self.controls.as_slice()[0].parent {
            layer.imp().rows.sync(&self.axis, owner, &self.input);
        }
    }
}

struct Intent {
    owner: Target,
    data: Snapshot,
    index: usize,
    released: bool,
}

#[derive(Default)]
pub(super) struct Surface {
    intent: RefCell<Option<Intent>>,
    handoff: RefCell<Option<Arc<std::sync::OnceLock<Option<Target>>>>>,
    batch: RefCell<Option<Batch>>,
    revealed: RefCell<HashMap<i32, (Fixed, Button, glib::SignalHandlerId)>>,
    native: Cell<bool>,
    requesting: Cell<bool>,
    direction: Cell<Option<gtk4::DirectionType>>,
    current: RefCell<Option<Current>>,
    live: RefCell<Vec<(Target, Native)>>,
    slots: RefCell<Vec<Option<Slot>>>,
    sources: RefCell<raster::Sources>,
    mounts: native::Mounts,
    pressed: Cell<Option<Target>>,
    held: glib::WeakRef<Button>,
    pending: RefCell<Option<(Target, glib::SourceId)>>,
}

struct Current {
    row: (Target, Native),
    button: (Target, Native),
}

impl Current {
    fn matches(&self, pair: &[Control]) -> bool {
        self.row.0 == pair[0].target && self.button.0 == pair[1].target
    }

    fn retire(self, layer: &Layer) {
        if self.button.1.widget.is_focus() {
            retire_press(&self.button.1.widget, layer.upcast_ref());
        }
        layer.remove(&self.row.1.widget);
    }
}

struct Slot {
    layout: pango::Layout,
    run: text::Run,
    title: String,
}

fn plain(c: &Control) -> bool {
    #[cfg(feature = "transfers")]
    if c.transfer.is_some() {
        return false;
    }
    #[cfg(all(feature = "commands", feature = "origin"))]
    if c.link.is_some() {
        return false;
    }
    c.enabled
        && !c.hidden
        && !c.modal
        && c.state == 0
        && c.sticky.is_none()
        && c.handle.is_none()
        && c.menu.is_none()
        && c.material.is_none()
        && c.port.is_none()
        && c.meta.opacity == 1.
        && !c.meta.has_hover
        && !c.meta.has_gesture
        && !c.meta.has_key
        && !c.meta.height_owner
        && !c.meta.height_drag
        && c.meta.popover.is_none()
        && !c.meta.toggle
        && !c.meta.pointer_ignored
        && !c.meta.negative_tab_index
        && !c.meta.retain_focus
        && c.meta.href.is_none()
        && c.meta.translation.is_none()
        && c.meta.scale.is_none()
        && c.meta.live.is_none()
        && c.meta.aria_keyshortcuts.is_none()
        && c.meta.dialog_command.is_none()
        && !c.meta.has_submit
        && !c.meta.role_log
}

#[cfg(all(feature = "wayland-desktop", not(feature = "commands")))]
pub(in crate::desktop) fn matches_template(
    owner: Target,
    program: &Snapshot,
    controls: &[Control],
) -> bool {
    eligible(owner, controls) && consistent(program, controls)
}

fn eligible(owner: Target, controls: &[Control]) -> bool {
    let Some(first) = controls.first() else {
        return false;
    };
    let w = first.rect.w;
    let h = first.rect.h;
    if w <= 0 || h <= 0 || controls.len() % 2 != 0 {
        return false;
    }
    let mut y = first.rect.y;
    for pair in controls.chunks_exact(2) {
        let (row, button) = (&pair[0], &pair[1]);
        if row.parent != Some(owner)
            || !native::plain_row(row)
            || !plain(row)
            || row.background.is_some()
            || row.symbol.is_some()
            || row.photo.is_some()
            || row.graphic.is_some()
            || row.rect != crate::Rect::new(0, y, w, h)
            || button.parent != Some(row.target)
            || button.role != Role::Button
            || button.kind != Kind::Pressable
            || button.group
            || !plain(button)
            || button.rect != crate::Rect::new(0, 0, w, h)
            || button.runs.len() != 1
            || !native::plain_caption(button)
            || !native::solid(button).is_some_and(|rgba| rgba & 255 == 255)
        {
            return false;
        }
        let Some(next) = y.checked_add(h) else {
            return false;
        };
        y = next;
    }
    true
}

impl Scroll {
    pub(in crate::desktop) fn collect_rows(&self) -> Vec<(Target, Native)> {
        let layer = self.content.downcast_ref::<Layer>().unwrap();
        layer
            .imp()
            .surface
            .get()
            .map(|s| s.live.take())
            .unwrap_or_default()
    }

    pub(in crate::desktop) fn project_rows(
        &self,
        owner: Target,
        controls: &mut std::vec::IntoIter<Control>,
        input: &Sender<Action>,
        allow: bool,
        program: Option<&Snapshot>,
        old: &mut HashMap<Target, Native>,
    ) {
        let layer = self.content.downcast_ref::<Layer>().unwrap();
        if layer.imp().surface.get().is_some_and(|s| s.native.get()) {
            return;
        }
        if !allow || !eligible(owner, controls.as_slice()) {
            // Reconcile through the same controls as an accessibility request.
            // The click that changed the template can still own keyboard focus.
            layer.realize_rows();
            old.extend(self.collect_rows());
            return;
        }
        let axis = self.window.vadjustment();
        let s = layer.imp().surface.get_or_init(|| {
            let weak = layer.downgrade();
            axis.connect_value_changed(move |axis| {
                if let Some(layer) = weak.upgrade().filter(|l| !l.surface().native.get()) {
                    if layer.imp().rows.local.get() {
                        layer.surface().cancel_offscreen(axis);
                    }
                    layer.queue_draw();
                }
            });
            layer.listen();
            Box::default()
        });
        if let Some(down) = s.pressed.get() {
            if !controls.as_slice().iter().any(|c| c.target == down) {
                s.pressed.set(None);
            }
        }
        // A newly selected button replaces the current one on this frame.
        // Updating the old button would style it just before removing it.
        let arrived = s
            .handoff
            .borrow_mut()
            .take_if(|v| v.get().is_some())
            .and_then(|v| v.get().copied().flatten());
        let next = s.cancel_focus().or(arrived).filter(|t| {
            layer.is_mapped()
                && controls
                    .as_slice()
                    .chunks_exact(2)
                    .any(|pair| pair[1].target == *t)
        });
        if next.is_none() {
            if let Some(mut cur) = s.current.take() {
                if let Some(pair) = controls.as_slice().chunks_exact(2).find(|p| cur.matches(p)) {
                    cur.row.1.apply(&pair[0], 0, &mut s.sources.borrow_mut());
                    cur.button.1.apply(&pair[1], 0, &mut s.sources.borrow_mut());
                    place(layer.upcast_ref(), &cur.row.1.widget, pair[0].rect);
                    s.current.replace(Some(cur));
                } else {
                    cur.retire(layer);
                }
            }
        }
        let batch = Batch {
            program: program
                .filter(|p| consistent(p, controls.as_slice()))
                .cloned(),
            controls: std::mem::take(controls),
            input: input.clone(),
            axis,
        };
        // An earlier reply can arrive after the next movement. Keep the
        // crossings that identify the visible window until it arrives.
        let same = batch
            .program
            .as_ref()
            .is_some_and(|p| s.batch.borrow().as_ref().is_some_and(|b| b.shares_rows(p)));
        if !same {
            if s.batch
                .borrow()
                .as_ref()
                .and_then(|b| b.program.as_ref())
                .is_some_and(|p| p.live)
            {
                s.pressed.set(None);
                s.held.set(None);
                s.intent.take();
            }
            layer.retire_revealed();
        }
        if let Some(p) = &batch.program {
            if batch.covers_view() || !same {
                self.rows.history.replace(Some(History {
                    height: f64::from(p.height),
                    band: self.quiet.get(),
                    origin: batch.axis.value(),
                    reported: false,
                    previous: None,
                    // A changed list can arrive after local movement but
                    // before the worker sees the crossing. Keep one request
                    // for the new table, bounded by its current extent.
                    last: (p.live && !batch.covers_view()).then(|| {
                        let extent = f64::from(p.height) * p.rows.len() as f64;
                        let maximum = (extent - batch.axis.page_size()).max(0.);
                        ScrollPosition {
                            offset: batch.axis.value().clamp(0., maximum),
                            maximum,
                        }
                    }),
                }));
            }
        }
        self.rows.local.set(batch.program.is_some());
        self.rows.place(&batch.axis, &self.document);
        s.batch.replace(Some(batch));
        if let Some(target) = next {
            layer.focus_selection(target);
        }
        layer.resume_press(owner);
        if s.requesting.get() && layer.realize_rows() {
            if let Some(direction) = s.direction.take() {
                layer.child_focus(direction);
            }
        }
        layer.queue_draw();
    }
}

impl Layer {
    fn surface(&self) -> &Surface {
        self.imp().surface.get().expect("list controller")
    }

    pub(super) fn defer_focus(&self, direction: gtk4::DirectionType) -> bool {
        if self.realize_rows() {
            return false;
        }
        self.surface().direction.set(Some(direction));
        true
    }

    fn retire_revealed(&self) {
        let s = self.surface();
        if s.revealed.borrow().is_empty() {
            return;
        }
        for (_, (row, button, signal)) in s.revealed.take() {
            button.disconnect(signal);
            self.remove(&row);
        }
    }

    // The accessibility bridge reads children synchronously. Give it the
    // visible buttons now and bind the same objects to real targets later.
    pub(super) fn accessible_rows(&self) {
        if self.realize_rows() {
            return;
        }
        let s = self.surface();
        let Some(batch) = s.batch.take() else { return };
        let data = batch.program.as_ref().unwrap();
        let first = &batch.controls.as_slice()[0];
        let owner = first.parent.unwrap();
        let h = f64::from(data.height);
        let top = batch.axis.value();
        let start = (top / h).floor() as usize;
        let end = ((top + batch.axis.page_size()) / h).ceil() as usize;
        let mut old = s.revealed.take();
        let mut after: Option<Fixed> = None;
        for i in start..end.min(data.rows.len()) {
            let y = i as i32 * data.height;
            if s.current
                .borrow()
                .as_ref()
                .is_some_and(|c| batch.pair_at(y).is_some_and(|p| c.matches(p)))
            {
                continue;
            }
            let item = old.remove(&y).unwrap_or_else(|| {
                let (row, button) = s
                    .mounts
                    .reveal(data.rows[i].name(), first.rect.w, data.height);
                let weak = self.downgrade();
                let data = data.clone();
                let signal = button.connect_clicked(move |_| {
                    if let Some(layer) = weak.upgrade() {
                        layer.surface().intent.replace(Some(Intent {
                            owner,
                            data: data.clone(),
                            index: i,
                            released: true,
                        }));
                    }
                });
                self.put(&row, 0., f64::from(y));
                (row, button, signal)
            });
            if item.0.prev_sibling().as_ref() != after.as_ref().map(|w| w.upcast_ref::<Widget>()) {
                item.0.insert_after(self, after.as_ref());
            }
            after = Some(item.0.clone());
            s.revealed.borrow_mut().insert(y, item);
        }
        for (_, (row, button, signal)) in old {
            button.disconnect(signal);
            self.remove(&row);
        }
        s.batch.replace(Some(batch));
        self.place_rows();
    }

    pub(super) fn realize_rows(&self) -> bool {
        let Some(s) = self.imp().surface.get() else {
            return true;
        };
        let Some(batch) = s.batch.take() else {
            return true;
        };
        if self.imp().rows.local.get() {
            batch.report(self);
            // Never expose buttons from a previous viewport. Keep drawing
            // while the engine names the controls for this position.
            if !batch.covers_view() {
                s.requesting.set(true);
                s.batch.replace(Some(batch));
                return false;
            }
            self.imp().rows.local.set(false);
        }
        s.requesting.set(false);
        s.intent.take();
        s.native.set(true);
        let down = s.pressed.take();
        s.slots.borrow_mut().clear();
        let mut current = s.current.take();
        let focus = s.cancel_focus();
        let mut selected = None;
        let mut after = None;
        for pair in batch.controls.as_slice().chunks_exact(2) {
            let item = if current.as_ref().is_some_and(|c| c.matches(pair)) {
                current.take().unwrap()
            } else {
                self.mount_pair(pair, &batch.input)
            };
            if down == Some(item.button.0) {
                // A query can expose this button between pointer down and up.
                // Only that widget can finish the layer's gesture.
                s.held.set(item.button.1.widget.downcast_ref::<Button>());
            }
            if focus == Some(item.button.0) {
                selected = Some(item.button.1.widget.clone());
            }
            let widget = &item.row.1.widget;
            if widget.prev_sibling() != after {
                widget.insert_after(self, after.as_ref());
            }
            after = Some(widget.clone());
            s.live.borrow_mut().extend([item.row, item.button]);
        }
        if let Some(old) = current {
            old.retire(self);
        }
        self.retire_revealed();
        self.place_rows();
        if let Some(button) = selected {
            button.grab_focus();
        }
        true
    }

    fn mount_pair(&self, pair: &[Control], input: &Sender<Action>) -> Current {
        let s = self.surface();
        let serial = Rc::new(Cell::new(0));
        let create = |c: &Control, widget| {
            let mut n = Native::bind(
                c,
                input.clone(),
                serial.clone(),
                &s.mounts,
                widget,
                #[cfg(feature = "providers")]
                &views::Registry::default(),
            )
            .expect("simple list control");
            n.apply(c, 0, &mut s.sources.borrow_mut());
            n
        };
        let revealed = s.revealed.borrow_mut().remove(&pair[0].rect.y);
        let (group, face) = revealed
            .map(|(row, button, signal)| {
                button.disconnect(signal);
                (row.upcast(), button.upcast())
            })
            .unzip();
        let row = create(&pair[0], group);
        let button = create(&pair[1], face);
        if row.widget.parent().is_none() {
            let fixed = row.widget.downcast_ref::<Fixed>().unwrap();
            button.widget.set_parent(fixed);
            self.put(fixed, 0., f64::from(pair[0].rect.y));
        }
        Current {
            row: (pair[0].target, row),
            button: (pair[1].target, button),
        }
    }

    fn place_rows(&self) {
        // Focus must see the displayed document coordinates immediately.
        // A newly attached child otherwise starts at the viewport origin.
        if let Some(layout) = self.layout_manager() {
            layout.allocate(self, self.width(), self.height(), self.baseline());
        }
        self.queue_draw();
    }

    fn focus_selection(&self, target: Target) {
        let s = self.surface();
        if !self.is_mapped() {
            return;
        }
        let Some(batch) = s.batch.take() else { return };
        let item = batch
            .controls
            .as_slice()
            .chunks_exact(2)
            .find(|p| p[1].target == target)
            .map(|pair| self.mount_pair(pair, &batch.input));
        s.batch.replace(Some(batch));
        let Some(item) = item else { return };
        let button = item.button.1.widget.clone().downcast::<Button>().unwrap();
        let old = s.current.replace(Some(item));
        self.place_rows();
        button.grab_focus();
        if let Some(old) = old {
            old.retire(self);
        }
    }

    fn resume_press(&self, owner: Target) {
        let s = self.surface();
        let Some(waiting) = s.intent.take() else {
            return;
        };
        let guard = s.batch.borrow();
        let Some(batch) = guard.as_ref() else { return };
        if owner != waiting.owner || !batch.shares_rows(&waiting.data) {
            return;
        }
        let y = waiting.index as i32 * waiting.data.height;
        let Some(pair) = batch.pair_at(y) else {
            s.intent.replace(Some(waiting));
            return;
        };
        let target = pair[1].target;
        if waiting.released {
            self.activate_target(target);
        } else {
            s.pressed.set(Some(target));
        }
    }

    fn activate_target(&self, target: Target) {
        let s = self.surface();
        let batch = s.batch.borrow();
        let Some(batch) = batch.as_ref() else { return };
        let action = match &batch.program {
            Some(p) if p.live => Action::RowPress(target, p.clone()),
            _ => Action::Press(target),
        };
        if batch.input.send(action).is_err() {
            return;
        }
        // Mount on publication. Mounting now paints the previous selection
        // and can postpone the new one by a whole refresh.
        s.cancel_focus();
        let weak = self.downgrade();
        let interval = self
            .frame_clock()
            .map(|c| c.refresh_info(glib::monotonic_time()).0)
            .filter(|t| *t > 0)
            .unwrap_or(16667);
        // A press that publishes nothing still needs keyboard focus.
        let id = glib::timeout_add_local_once(
            std::time::Duration::from_micros(interval as u64),
            move || {
                if let Some(layer) = weak.upgrade() {
                    layer.surface().pending.take();
                    layer.focus_selection(target);
                }
            },
        );
        s.pending.replace(Some((target, id)));
    }

    fn listen(&self) {
        let click = gtk4::GestureClick::new();
        click.set_button(1);
        click.connect_pressed(|click, _, x, y| {
            let Some(layer) = click.widget().and_downcast::<Layer>() else {
                return;
            };
            let s = layer.surface();
            s.held.set(None);
            if s.native.get() {
                return;
            }
            s.pressed.set(None);
            s.intent.take();
            s.handoff.take();
            let next = s.hit(x, y);
            if let Some(b) = s.batch.borrow().as_ref() {
                if let Some(intent) = b.intent(x, y) {
                    // A press is the first application input since the scroll.
                    // Update the engine's window even for a retained button.
                    if next.is_none() {
                        let defer = intent.data.live
                            && !s.requesting.get()
                            && layer.imp().rows.joins_press.get();
                        s.intent.replace(Some(intent));
                        if defer {
                            return;
                        }
                    }
                    b.report(&layer);
                }
            }
            if next.is_none() {
                return;
            }
            if s.current
                .borrow()
                .as_ref()
                .is_some_and(|c| Some(c.button.0) == next)
            {
                return;
            }
            s.pressed.set(next);
        });
        click.connect_released(|click, _, x, y| {
            let Some(layer) = click.widget().and_downcast::<Layer>() else {
                return;
            };
            let s = layer.surface();
            if let Some(button) = s.held.upgrade() {
                s.held.set(None);
                if button.is_sensitive()
                    && layer.pick(x, y, gtk4::PickFlags::DEFAULT).as_ref()
                        == Some(button.upcast_ref())
                {
                    button.grab_focus();
                    button.emit_clicked();
                }
                return;
            }
            if let Some(mut waiting) = s.intent.take() {
                let guard = s.batch.borrow();
                if guard
                    .as_ref()
                    .and_then(|b| b.intent(x, y))
                    .is_some_and(|i| {
                        i.index == waiting.index
                            && i.owner == waiting.owner
                            && Arc::ptr_eq(&i.data.rows, &waiting.data.rows)
                    })
                {
                    if waiting.data.live
                        && !s.requesting.get()
                        && layer.imp().rows.joins_press.get()
                    {
                        if let Some(history) = layer.imp().rows.history.borrow_mut().as_mut() {
                            if let Some(last) = history.last.filter(|_| !history.reported) {
                                let completion = Arc::new(std::sync::OnceLock::new());
                                let jump = worker::Jump {
                                    owner: waiting.owner,
                                    data: waiting.data,
                                    index: waiting.index,
                                    positions: [history.previous, Some(last)],
                                    key: None,
                                    completion: completion.clone(),
                                };
                                if guard
                                    .as_ref()
                                    .unwrap()
                                    .input
                                    .send(Action::Jump(Box::new(jump)))
                                    .is_ok()
                                {
                                    history.reported = true;
                                    s.cancel_focus();
                                    s.handoff.replace(Some(completion));
                                }
                                return;
                            }
                        }
                    }
                    waiting.released = true;
                    s.intent.replace(Some(waiting));
                }
                return;
            }
            let Some(target) = s.pressed.take() else {
                return;
            };
            if s.hit(x, y) != Some(target) {
                return;
            }
            layer.activate_target(target);
        });
        click.connect_cancel(|click, _| {
            if let Some(layer) = click.widget().and_downcast::<Layer>() {
                layer.surface().intent.take();
                layer.surface().pressed.take();
                layer.surface().held.set(None);
            }
        });
        self.add_controller(click);
    }
}

impl Surface {
    fn cancel_offscreen(&self, axis: &Adjustment) {
        let top = axis.value();
        let bottom = top + axis.page_size();
        let outside = |y: i32, h: i32| f64::from(y + h) <= top || f64::from(y) >= bottom;
        if let Some(down) = self.pressed.get() {
            if let Some(batch) = self.batch.borrow().as_ref() {
                if batch.controls.as_slice().chunks_exact(2).any(|pair| {
                    let rect = pair[0].rect;
                    pair[1].target == down && outside(rect.y, rect.h)
                }) {
                    self.pressed.set(None);
                }
            }
        }
        self.intent
            .borrow_mut()
            .take_if(|i| !i.released && outside(i.index as i32 * i.data.height, i.data.height));
    }

    fn cancel_focus(&self) -> Option<Target> {
        let (target, id) = self.pending.take()?;
        id.remove();
        Some(target)
    }

    fn hit(&self, x: f64, y: f64) -> Option<Target> {
        let guard = self.batch.borrow();
        let rows = guard.as_ref()?.controls.as_slice();
        let rect = rows.first()?.rect;
        if !x.is_finite() || !y.is_finite() || x < 0. || x >= rect.w as f64 || y < rect.y as f64 {
            return None;
        }
        let index = ((y - rect.y as f64) / rect.h as f64).floor() as usize;
        Some(rows.get(index.checked_mul(2)?.checked_add(1)?)?.target)
    }

    pub(super) fn paint(&self, layer: &Layer, snapshot: &gtk4::Snapshot) -> bool {
        let batch = self.batch.borrow();
        let Some(batch) = batch.as_ref() else {
            return false;
        };
        let top = layer.imp().rows.visible(&batch.axis);
        let bottom = top + batch.axis.page_size().max(1.);
        let mut slots = self.slots.borrow_mut();
        let rows = batch.controls.as_slice();
        let height = rows[0].rect.h;
        // Keep each overlapping row in its own slot in both directions.
        // A partially clipped row can appear at each edge of the page.
        let needed = ((bottom - top) / f64::from(height)).ceil() as usize + 1;
        let (first, last) = if let Some(program) = &batch.program {
            (
                (top / height as f64).floor().max(0.) as usize,
                ((bottom / height as f64).ceil() as usize).min(program.rows.len()),
            )
        } else {
            (0, rows.len() / 2)
        };
        let capacity = needed.min(
            batch
                .program
                .as_ref()
                .map_or(rows.len() / 2, |p| p.rows.len()),
        );
        slots.resize_with(capacity, || None);
        #[allow(deprecated)]
        let ink = layer.style_context().color();
        let current = self.current.borrow();
        for i in first..last {
            let (r, caption, fill, run, pair) = if let Some(p) = &batch.program {
                let r = crate::Rect::new(0, i as i32 * height, rows[0].rect.w, height);
                let pair = current.as_ref().and_then(|_| batch.pair_at(r.y));
                (
                    r,
                    &p.rows[i].caption,
                    p.fill(i),
                    rows[1].runs[0].whole(),
                    pair,
                )
            } else {
                let pair = &rows[2 * i..2 * i + 2];
                let r = pair[0].rect;
                if f64::from(r.y + r.h) <= top {
                    continue;
                }
                if f64::from(r.y) >= bottom {
                    break;
                }
                let c = &pair[1];
                (
                    r,
                    &c.title,
                    c.background.unwrap().background_light,
                    c.runs[0],
                    Some(pair),
                )
            };
            if let Some(item) = current
                .as_ref()
                .filter(|item| pair.is_some_and(|p| item.matches(p)))
            {
                layer.snapshot_child(&item.row.1.widget, snapshot);
                continue;
            }
            raster::fill(snapshot, r, fill);
            let index = r.y.div_euclid(height).rem_euclid(capacity as i32) as usize;
            let slot = slots[index].get_or_insert_with(|| {
                let layout = layer.create_pango_layout(None);
                layout.set_ellipsize(pango::EllipsizeMode::End);
                Slot {
                    layout,
                    run,
                    title: String::new(),
                }
            });
            if &slot.title != caption || slot.run != run {
                if batch.program.is_none() {
                    let attrs = self
                        .sources
                        .borrow_mut()
                        .caption(&rows[2 * i + 1], Some(run));
                    slot.layout.set_attributes(Some(&attrs));
                } else if slot.title.is_empty() || slot.run != run {
                    slot.layout.set_attributes(Some(&run.attributes()));
                }
                slot.layout.set_text(caption);
                slot.run = run;
                slot.title.clone_from(caption);
            }
            text::draw_caption(snapshot, r, &slot.layout, &ink);
        }
        true
    }
}

fn consistent(program: &Snapshot, controls: &[Control]) -> bool {
    let h = program.height;
    let y = controls[0].rect.y;
    if y < 0 || y % h != 0 || controls[0].rect.h != h {
        return false;
    }
    let start = (y / h) as usize;
    controls.chunks_exact(2).enumerate().all(|(n, pair)| {
        let i = start + n;
        let c = &pair[1];
        program.rows.get(i).is_some_and(|r| {
            r.caption == c.title
                && r.name() == c.name
                && program.fill(i) == c.background.unwrap().background_light
                && c.runs[0].whole() == controls[1].runs[0].whole()
        })
    })
}

impl Batch {
    fn intent(&self, x: f64, y: f64) -> Option<Intent> {
        let program = self.program.as_ref()?;
        let row = &self.controls.as_slice()[0];
        if !x.is_finite() || !y.is_finite() || x < 0. || x >= row.rect.w as f64 || y < 0. {
            return None;
        }
        let index = (y / program.height as f64).floor() as usize;
        program.rows.get(index)?;
        Some(Intent {
            owner: row.parent?,
            data: program.clone(),
            index,
            released: false,
        })
    }
}
