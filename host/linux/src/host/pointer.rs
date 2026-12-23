//! A pointer and a finger (LLP 1231 D11), aimed at the frame presented. The rules are the
//! cases exact2 holds its own presenter to (`host/painted/src/presenter/touch_tests.rs`),
//! which are the web's and Android's.

use super::{Calls, Host, Http};
use crate::keys::{Held, Keys};
use exact_core_engine::{CoreEngine, DataPath};
use exact_engine_api::{Engine, Event, Verdict};
use exact_scene::flag;

#[cfg(feature = "slider")]
mod slider;
#[cfg(feature = "slider")]
pub(super) use slider::Slider;

/// How far a finger may drift from where it came down and still tap, in pixels: Android's
/// touch slop (`ViewConfiguration.getScaledTouchSlop`, 8 dp).
pub const TOUCH_SLOP: f32 = 8.0;

/// A finger on the display.
#[derive(Clone, Copy)]
pub(super) struct Contact {
    id: i32,
    down: (f32, f32),
    /// The control under the finger as it came down.
    target: Option<u32>,
    /// Once the finger has left the slop: the scroller it moves, and where it last was.
    pan: Option<(Option<u32>, f32)>,
}

impl<
        C: Calls,
        H: Http,
        const DATA: bool,
        const EDITS: bool,
        const ROUTES: bool,
        const SELECT: u32,
    > Host<C, H, DATA, EDITS, ROUTES, SELECT>
where
    CoreEngine<DATA, EDITS, ROUTES, SELECT>: DataPath,
{
    /// A secondary press never activates the control's primary action.
    /// Keyboard requests require a visible part of the focused control.
    pub fn context_menu(&mut self, at: Option<(f32, f32)>) -> Result<(), String> {
        self.pointer_leave();
        let target = match at {
            Some((x, y)) => self.hit(x, y),
            None => self.focus.filter(|&id| {
                self.presented
                    .iter()
                    .flat_map(|frame| &frame.controls)
                    .any(|c| c.node == id && !c.rect.intersect(c.clip).is_empty())
            }),
        };
        #[cfg(feature = "shortcut-menu")]
        let opener = {
            self.shortcut = None;
            self.prevented = false;
            target.and_then(|n| self.shortcut_owner(n))
        };
        if let Some(node) = target.filter(|&n| self.enabled(n) && !self.inert(n)) {
            self.engine.terminal_context_menu(node)?;
            self.settle()?;
            #[cfg(feature = "shortcut-menu")]
            if !self.prevented {
                self.shortcut = opener
                    .and_then(|owner| self.read_shortcut(owner))
                    .map(std::sync::Arc::new);
            }
        }
        Ok(())
    }

    /// Press `node` as the frame shows it.
    pub fn press(&mut self, node: u32) -> Result<(), String> {
        self.press_with(node, Event::Press { node })
    }

    fn post_press(&mut self, event: Event) -> Result<(), String> {
        let posted = self.engine.post(event);
        if posted != Verdict::Queued {
            return Err(format!("press refused: {posted:?}"));
        }
        self.settle_from(true)
    }

    fn press_with(&mut self, node: u32, event: Event) -> Result<(), String> {
        let meta = self.companion.nodes.get(&node);
        if !self.enabled(node) || self.inert(node) {
            return Ok(());
        }
        #[cfg(feature = "toggles")]
        if self.kind(node) == Some(exact_scene::Kind::Select) {
            self.opened = Some(node);
            return Ok(());
        }
        if meta.is_some_and(|m| m.popover.is_some()) {
            let Some(binding) = self.menu_binding(node) else {
                return Ok(());
            };
            if meta.is_some_and(|m| m.has_press) {
                self.prevented = false;
                self.post_press(event)?;
                if self.prevented || self.menu_binding(node).as_ref() != Some(&binding) {
                    return Ok(());
                }
            }
            self.menus.activate(binding);
            self.project_panes();
            self.stale = true;
            return Ok(());
        }
        if let Some(path) = meta
            .filter(|m| !m.has_press)
            .and_then(|m| m.href.as_deref())
            .filter(|path| path.starts_with('/') && !path.starts_with("//"))
        {
            let fragment = path.split_once('#').map(|(_, part)| part.to_owned());
            if self.engine.open(path).is_ok() {
                self.finish_link(fragment)?;
            }
            return Ok(());
        }
        #[cfg(feature = "web-links")]
        if let Some(address) = meta.filter(|m| !m.has_press).and_then(|m| m.href.clone()) {
            self.browse(&address);
            return Ok(());
        }
        let command = meta.and_then(|m| m.dialog_command.clone());
        self.prevented = false;
        if command.is_none() || meta.is_some_and(|m| m.has_press) {
            self.post_press(event)?;
        }
        if let Some((action, id)) = command.filter(|_| !self.prevented && self.enabled(node)) {
            match action.as_str() {
                "show-modal" if self.find(&id).is_some() => {
                    self.engine.show_terminal_modal(&id);
                    self.settle()?;
                }
                "close" | "request-close" => self.close_dialog(&id, action == "request-close")?,
                _ => {}
            }
        }
        Ok(())
    }

    /// The pointer's button went down at a point of the frame presented. The focus moves
    /// to the control there, and is shown only on a field; a press on no control takes the
    /// focus from where it was.
    pub fn pointer_down(&mut self, x: f32, y: f32) -> Result<(), String> {
        self.pointer_leave();
        #[cfg(feature = "pointing")]
        if self.grip_bar(x, y) {
            return self.settle();
        }
        self.pressed = self.hit(x, y);
        self.aim(self.pressed);
        #[cfg(feature = "dialogs")]
        self.press_outside(x, y);
        #[cfg(feature = "slider")]
        self.begin_slider(x);
        self.settle()
    }

    /// A passive repaint can wait until the current press resolves.
    pub fn pointer_pressed(&self) -> bool {
        self.pressed.is_some()
    }

    /// The pointer's button came up at a point: the control it went down on is pressed if
    /// the pointer is still on it.
    pub fn pointer_up(&mut self, x: f32, y: f32) -> Result<(), String> {
        self.pointer_up_with(x, y, Held::of(self.modifiers))
    }

    /// Use the modifiers sampled with the release, before returning to the display loop.
    pub fn pointer_up_with(&mut self, x: f32, y: f32, held: Held) -> Result<(), String> {
        #[cfg(feature = "pointing")]
        if self.release_bar() {
            self.settle()?;
            return self.settle_hover();
        }
        #[cfg(feature = "slider")]
        if self.slider.is_some() {
            return self.release_slider(x);
        }
        match self.pressed.take() {
            Some(node) if !self.click_canceled && self.hit(x, y) == Some(node) => {
                let modifiers = held.shift as u8
                    | (held.control as u8) << 1
                    | (held.alt as u8) << 2
                    | (held.meta as u8) << 3;
                let event = Event::MousePress {
                    node,
                    x,
                    y,
                    modifiers,
                };
                self.activate(node, event)
            }
            #[cfg(feature = "dialogs")]
            None => self.release_outside(x, y),
            _ => Ok(()),
        }
    }

    /// The pointer left the display or the seat lost its pointer: nothing stays pressed.
    pub fn pointer_leave(&mut self) {
        #[cfg(feature = "pointing")]
        self.release_bar();
        #[cfg(feature = "slider")]
        if self.slider.take().is_some() {
            self.stale = true;
        }
        self.pressed = None;
        self.click_canceled = false;
    }

    /// The wheel turned over a point by `dy` pixels, down when positive: the innermost
    /// scroller there that can move that way moves.
    pub fn wheel(&mut self, x: f32, y: f32, dy: f32) -> Result<(), String> {
        self.wheel_series(x, y, dy, std::iter::empty())
    }

    /// Sample consecutive turns at one point in one direction. Stop polling at
    /// an edge or on overlapping ports so the next turn can choose another target.
    pub fn wheel_series(
        &mut self,
        x: f32,
        y: f32,
        dy: f32,
        more: impl Iterator<Item = f32>,
    ) -> Result<(), String> {
        if let Some((node, single)) = self.scroll_target((x, y), dy) {
            #[cfg(feature = "pointing")]
            if self.snaps(node, crate::bars::Axis::Down) {
                return self.wheel_turn(x, y, crate::bars::Axis::Down, dy);
            }
            if let Some((_, most)) = self.port(node) {
                let mut next = self.offset(node);
                for delta in std::iter::once(dy).chain(more) {
                    let before = next;
                    next = (before + delta).clamp(0., most);
                    if !single || next == before || next == 0. || next == most {
                        break;
                    }
                }
                self.user_scroll(node, next, most);
            }
        }
        self.settle()
    }

    /// A finger came down at a point of the frame presented. One finger is followed: a
    /// second, while the first is down, is not.
    pub fn touch_down(&mut self, id: i32, x: f32, y: f32) {
        let target = self.hit(x, y);
        self.contact.get_or_insert(Contact {
            id,
            down: (x, y),
            target,
            pan: None,
        });
    }

    /// The finger moved. Within the slop of where it came down it is still a tap. Past
    /// it the finger pans: the innermost scroller under where it came down that can move
    /// that way follows it from there, and the lift presses nothing.
    pub fn touch_move(&mut self, id: i32, x: f32, y: f32) -> Result<(), String> {
        let Some(mut contact) = self.contact.filter(|contact| contact.id == id) else {
            return Ok(());
        };
        match contact.pan {
            None => {
                let (dx, dy) = (x - contact.down.0, y - contact.down.1);
                if dx.hypot(dy) <= self.slop {
                    return Ok(());
                }
                let target = self.scroll_target(contact.down, -dy).map(|(node, _)| node);
                contact.pan = Some((target, y));
            }
            Some((scroller, last)) => {
                if let Some(scroller) = scroller {
                    self.scroll_node(scroller, last - y);
                }
                contact.pan = Some((scroller, y));
            }
        }
        self.contact = Some(contact);
        self.settle()
    }

    /// The finger lifted. A tap moves the focus to the control it came down on, as a
    /// pointer's press does, and presses it.
    pub fn touch_up(&mut self, id: i32) -> Result<(), String> {
        let Some(contact) = self.contact.filter(|contact| contact.id == id) else {
            return Ok(());
        };
        self.contact = None;
        if contact.pan.is_some() {
            return Ok(());
        }
        self.aim(contact.target);
        match contact.target {
            Some(node) => self.activate(node, Event::Press { node }),
            None => self.settle(),
        }
    }

    /// The display took the finger away: nothing is pressed.
    pub fn touch_cancel(&mut self) {
        self.contact = None;
    }

    /// Use `slop` as the distance a finger may drift and still tap, for a display whose
    /// system gives its own, or for a check that seeds another.
    pub fn slop_with(&mut self, slop: f32) {
        self.slop = slop;
    }

    /// A disabled control still shields the controls below it.
    pub(super) fn hit(&self, x: f32, y: f32) -> Option<u32> {
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        let (x, y) = (x.floor() as i32, y.floor() as i32);
        let mut controls = self.presented()?.controls.iter();
        let hit = controls.rfind(|c| c.covers(x, y));
        hit.map(|c| c.node)
    }

    /// The scroll target and whether it is the only port at the point. At an edge only
    /// an ancestor can take over. Otherwise keep the top port for a pan that reverses.
    fn scroll_target(&self, (x, y): (f32, f32), by: f32) -> Option<(u32, bool)> {
        let (x, y) = (x.floor() as i32, y.floor() as i32);
        let ports = self.presented.as_ref()?.scrollers.iter().rev();
        let mut hits = ports.filter(|s| s.port.contains(x, y)).peekable();
        let top = hits.next()?.node;
        let single = hits.peek().is_none();
        if single || self.room(top, by) {
            return Some((top, single));
        }
        let parent = hits.find(|s| self.inside(top, s.node) && self.room(s.node, by));
        Some((parent.map_or(top, |s| s.node), false))
    }

    /// Move the focus as a press at `target` does: to an enabled control that takes the
    /// focus, and from everything for a press on none. A disabled control leaves the
    /// focus where it is. A focus a pointer placed is not shown, but on a field.
    fn aim(&mut self, target: Option<u32>) {
        let flags = |node: u32| self.snapshot.item(node).map_or(0, |item| item.node.flags);
        let takes = flag::FOCUSABLE | flag::EDITABLE;
        let before = self.painted_focus();
        self.focus = match target {
            Some(node) if flags(node) & flag::DISABLED != 0 => return,
            Some(node) if flags(node) & takes != 0 => Some(node),
            _ => None,
        };
        self.ring = false;
        self.stale |= before != self.painted_focus();
    }

    /// Press `node` as a click or a tap does. A field is not pressed: with no keyboard to
    /// type on, the system's keyboard is put up for it.
    fn activate(&mut self, node: u32, event: Event) -> Result<(), String> {
        if self.enabled(node) && self.editable(node) {
            if matches!(self.keys, Keys::Keypad(_)) {
                self.ask_keyboard(node);
            }
        } else if self.enabled(node) && self.pressable(node) {
            return self.press_with(node, event);
        }
        self.settle()
    }
}

#[cfg(feature = "drag-source")]
impl<C: Calls, H: Http> Host<C, H> {
    /// Transfer a live pointer press at its original position to the drag presenter.
    pub fn take_drag_source(
        &mut self,
        at: (f32, f32),
    ) -> Option<exact_core_engine::drag::DragSource> {
        let node = self.pressed?;
        if self.stale() || self.click_canceled || self.hit(at.0, at.1) != Some(node) {
            return None;
        }
        let source = self.engine.drag_source(node)?;
        self.pointer_leave();
        Some(source)
    }
}
