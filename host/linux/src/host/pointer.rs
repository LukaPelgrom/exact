//! A pointer and a finger (LLP 1231 D11), aimed at the frame presented. The rules are the
//! cases exact2 holds its own presenter to (`host/painted/src/presenter/touch_tests.rs`),
//! which are the web's and Android's.

use super::{Calls, Host, Http};
use crate::keys::Keys;
use exact_core_engine::{CoreEngine, DataPath};
use exact_scene::flag;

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
        self.pressed = None;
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

    /// The pointer's button went down at a point of the frame presented. The focus moves
    /// to the control there, and is shown only on a field; a press on no control takes the
    /// focus from where it was.
    pub fn pointer_down(&mut self, x: f32, y: f32) -> Result<(), String> {
        self.pressed = self.hit(x, y);
        self.aim(self.pressed);
        self.settle()
    }

    /// A passive repaint can wait until the current press resolves.
    pub fn pointer_pressed(&self) -> bool {
        self.pressed.is_some()
    }

    /// The pointer's button came up at a point: the control it went down on is pressed if
    /// the pointer is still on it.
    pub fn pointer_up(&mut self, x: f32, y: f32) -> Result<(), String> {
        match self.pressed.take() {
            Some(pressed) if self.hit(x, y) == Some(pressed) => self.activate(pressed),
            _ => Ok(()),
        }
    }

    /// The pointer left the display or the seat lost its pointer: nothing stays pressed.
    pub fn pointer_leave(&mut self) {
        self.pressed = None;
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
            if let Some((_, most)) = self.port(node) {
                let mut next = self.offset(node);
                for delta in std::iter::once(dy).chain(more) {
                    let before = next;
                    next = (before + delta).clamp(0., most);
                    if !single || next == before || next == 0. || next == most {
                        break;
                    }
                }
                self.scroll_to(node, next, most);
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
            Some(target) => self.activate(target),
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

    /// The topmost control the presented frame shows at a point.
    fn hit(&self, x: f32, y: f32) -> Option<u32> {
        let (x, y) = (x.floor() as i32, y.floor() as i32);
        let controls = &self.presented.as_ref()?.controls;
        let mut over = controls.iter().rev();
        let shown = over.find(|control| control.rect.intersect(control.clip).contains(x, y));
        shown.map(|control| control.node)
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
    fn activate(&mut self, node: u32) -> Result<(), String> {
        if self.enabled(node) && self.editable(node) {
            if matches!(self.keys, Keys::Keypad(_)) {
                self.ask_keyboard(node);
            }
        } else if self.enabled(node) && self.pressable(node) {
            return self.press(node);
        }
        self.settle()
    }
}
