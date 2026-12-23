//! A keyboard to type on (LLP 1231 D10). A key is its Linux key code, named by the key
//! map copied from exact2 (`keymap.rs`) with Shift as held. What a key then does is what
//! exact2's keyboard does (`host/painted/src/presenter/shortcuts.rs` and
//! `keyboard_tests.rs`), which is what the web does.

use super::{After, Calls, Editing, Editor, Host, Http};
use crate::font;
use crate::keymap;
use crate::keys::{Held, Keys};
use crate::paint::field_value;
use exact_core_engine::{CoreEngine, DataPath};
use exact_scene::Kind;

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
    /// Focus events share the input queue with text changes. A blur
    /// belongs to the edit that started it, even if the field survives.
    pub fn editor_focus(&mut self, field: Editor, entered: bool) -> Result<(), String> {
        let node = field.node;
        if self.inert(node)
            || !self.snapshot.item(node).is_some_and(|i| {
                i.node.generation == field.generation && Kind::of(i.node.kind) == Some(Kind::Field)
            })
        {
            return Ok(());
        }
        if entered {
            if !self.enabled(node)
                || self
                    .editor
                    .as_ref()
                    .is_some_and(|e| e.field.serial >= field.serial)
            {
                return Ok(());
            }
            let initial = self
                .engine
                .terminal_needs_commit(node)
                .then(|| self.field_text(node).to_owned());
            self.editor = Some(Editing {
                field,
                initial,
                changed: None,
            });
        } else {
            let Some(edit) = self.editor.as_mut().filter(|e| e.field == field) else {
                return Ok(());
            };
            if let Some(text) = edit
                .changed
                .take()
                .filter(|v| Some(v) != edit.initial.as_ref())
            {
                self.engine.terminal_change(node, &text)?;
                self.settle()?;
                if self.editor.is_none() {
                    return Ok(());
                }
            }
            self.editor = None;
        }
        self.engine.terminal_focus(node, entered)?;
        self.settle()
    }

    pub fn take_native_blur(&mut self) -> Option<Editor> {
        self.blur
            .take()
            .filter(|field| self.editor.as_ref().is_some_and(|e| e.field == *field))
    }

    /// Say which keys the display's keyboard is. A session boots with a keyboard to type on.
    pub fn keys_are(&mut self, keys: Keys) {
        self.keys = keys;
        self.stale = true;
    }

    /// The keys held as the keyboard arrives at the app, by Linux key code, or none as it
    /// leaves: the modifiers among them are held for the keys that follow.
    pub fn keys_held(&mut self, codes: &[u32]) {
        let bits = codes.iter().filter_map(|&code| Held::bit(code));
        self.modifiers = bits.fold(0, |held, bit| held | bit);
    }

    /// A key of the display's keyboard went down, by its Linux key code, or repeats while
    /// it is held. On a keypad the code is the key its table gives ([`Host::key`]); on a
    /// keyboard it is the key a US keyboard has there ([`Host::stroke`]).
    pub fn key_down(&mut self, code: u32, repeat: bool) -> Result<After, String> {
        if let Keys::Keypad(keypad) = self.keys {
            let key = keypad
                .iter()
                .find(|&&(at, _)| at == code)
                .map(|&(_, key)| key);
            return match (key, repeat) {
                (Some(key), false) => self.key(key),
                (Some(key), true) => self.repeat(key),
                (None, _) => Ok(After::Stay),
            };
        }
        let modifier = Held::bit(code);
        self.modifiers |= modifier.unwrap_or(0);
        let held = Held::of(self.modifiers);
        match keymap::key(code, held.shift) {
            Some((_, name)) if !(repeat && modifier.is_some()) => self.stroke(name, held, repeat),
            _ => Ok(After::Stay),
        }
    }

    /// A key of the display's keyboard came up.
    pub fn key_up(&mut self, code: u32) {
        self.modifiers &= !Held::bit(code).unwrap_or(0);
    }

    #[cfg(feature = "paired-arrows")]
    fn arrow_owner(&self, name: &str, grid: Option<&str>) -> Option<(u32, u32, u64)> {
        let node = self.live_focus()?;
        if grid.is_none() {
            let mut at = node;
            while let Some(parent) = self.snapshot.parent(at) {
                if self.companion.nodes.get(&at).is_some_and(|m| m.has_key) {
                    return None;
                }
                at = parent;
            }
        }
        self.arrow_target(name, grid, node)
    }

    #[cfg(feature = "paired-arrows")]
    fn arrow_target(&self, name: &str, grid: Option<&str>, node: u32) -> Option<(u32, u32, u64)> {
        if let Some(id) = grid {
            let target = self.companion.nodes.get(&node)?;
            if target.id.as_deref() != Some(id) && target.test_id.as_deref() != Some(id) {
                return None;
            }
            if self.has_arrow_shortcut(name) {
                return None;
            }
        }
        if !self.enabled(node)
            || self.editable(node)
            || self.inert(node)
            || !self.companion.open_modals.is_empty()
            || self.answers(name, Held::default(), false).is_some()
        {
            return None;
        }
        Some((
            node,
            self.snapshot.item(node)?.node.generation,
            self.deliveries,
        ))
    }

    // A shortcut may mount before the next frame's controls exist.
    #[cfg(feature = "paired-arrows")]
    fn has_arrow_shortcut(&self, name: &str) -> bool {
        self.companion
            .nodes
            .values()
            .filter_map(|m| m.aria_keyshortcuts.as_deref())
            .flat_map(str::split_ascii_whitespace)
            .any(|key| crate::keys::chord_matches(key, name, Held::default()))
    }

    #[cfg(feature = "paired-arrows")]
    fn horizontal_owner(&self, name: &str) -> Option<impl Eq> {
        if !matches!(name, "ArrowLeft" | "ArrowRight") || self.has_arrow_shortcut(name) {
            return None;
        }
        let &[root] = self.snapshot.roots() else {
            return None;
        };
        let root = self.arrow_target(name, None, root)?;
        let focus = match self.focus {
            None => None,
            Some(node) if self.kind(node) == Some(Kind::Range) => return None,
            Some(_) => Some(self.arrow_owner(name, None)?),
        };
        let header = &self.snapshot.header;
        Some((header.session, header.generation, root, focus))
    }

    /// Group plain horizontal steps while one permanent root retains ownership.
    #[cfg(feature = "paired-arrows")]
    pub fn sample_horizontal<'a>(
        &mut self,
        name: &str,
        next: impl FnMut() -> Option<&'a str>,
    ) -> Result<Option<(After, bool)>, String> {
        if self.stale() || !self.ready_for_moves() {
            return Ok(None);
        }
        let Some(owner) = self.horizontal_owner(name) else {
            return Ok(None);
        };
        self.sample_steps(name, next, |host, key| {
            host.horizontal_owner(key).as_ref() == Some(&owner)
        })
    }

    #[cfg(feature = "paired-arrows")]
    fn ready_for_moves(&mut self) -> bool {
        self.deadline().is_none() && self.unanswered() == 0 && !self.pointer_pressed()
    }

    /// Poll after each accepted grid arrow. The caller holds only the last
    /// message polled. Return whether that message was consumed.
    #[cfg(feature = "paired-arrows")]
    pub fn sample_moves<'a>(
        &mut self,
        name: &str,
        grid: Option<&str>,
        next: impl FnMut() -> Option<&'a str>,
    ) -> Result<Option<(After, bool)>, String> {
        const ARROWS: [&str; 4] = ["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown"];
        let is_arrow = ARROWS.contains(&name);
        let jump = grid.is_some() && matches!(name, "Home" | "End");
        if !(jump || is_arrow) || self.stale() || !self.ready_for_moves() {
            return Ok(None);
        }
        if grid.is_some() && is_arrow {
            let owner = if self.focus.is_none() {
                let Some(frame) = self.presented() else {
                    return Ok(None);
                };
                let mut matches = frame
                    .controls
                    .iter()
                    .filter_map(|c| self.arrow_target(name, grid, c.node));
                match (matches.next(), matches.next()) {
                    (Some(owner), None) => owner,
                    _ => return Ok(None),
                }
            } else if let Some(owner) = self.arrow_owner(name, grid) {
                owner
            } else {
                return Ok(None);
            };
            return self.sample_steps(name, next, |host, key| {
                ARROWS.contains(&key) && host.arrow_owner(key, grid) == Some(owner)
            });
        }
        let Some(owner) = self.arrow_owner(name, grid) else {
            return Ok(None);
        };
        if jump
            && ARROWS
                .iter()
                .any(|k| self.answers(k, Held::default(), false).is_some())
        {
            return Ok(None);
        }
        // A fast reply to this step must not overtake a key already
        // ahead of its wake in the window queue.
        self.defer_replies = true;
        let first = self.stroke(name, Held::default(), false);
        self.defer_replies = false;
        let after = first?;
        let second = (after == After::Stay && self.prevented)
            .then(next)
            .flatten()
            .filter(|key| *key == name && !jump || jump && ARROWS.contains(key));
        if let Some(key) = second {
            if self.deadline().is_none()
                && (grid.is_none() || self.unanswered() == 0)
                && Some(owner) == self.arrow_owner(key, grid)
            {
                return Ok(Some((self.stroke(key, Held::default(), false)?, true)));
            }
        }
        self.settle()?;
        // Matching arrows in a collection retire together on focus loss.
        // A rejected grid key keeps its original frame for normal dispatch.
        Ok(Some((after, grid.is_none() && second.is_some())))
    }

    #[cfg(feature = "paired-arrows")]
    fn sample_steps<'a>(
        &mut self,
        name: &str,
        mut next: impl FnMut() -> Option<&'a str>,
        accepts: impl Fn(&Self, &str) -> bool,
    ) -> Result<Option<(After, bool)>, String> {
        use exact_engine_api::{Engine, Verdict};
        let mut key = name;
        let mut remaining = 4;
        let (after, consumed) = loop {
            self.defer_replies = true;
            let step = self.stroke(key, Held::default(), false);
            self.defer_replies = false;
            let after = step?;
            remaining -= 1;
            if remaining == 0 || after != After::Stay || !self.prevented || !self.ready_for_moves()
            {
                break (after, true);
            }
            let Some(candidate) = next() else {
                break (after, false);
            };
            if !accepts(self, candidate) {
                break (after, false);
            }
            // A held revision would defer the next focus command until
            // presentation. Retire it without claiming it was displayed.
            if let Some(revision) = self.unshown.take() {
                if self.engine.refuse(self.acknowledgement(revision)) != Verdict::Accepted {
                    return Err("Cannot retire an intermediate navigation revision".into());
                }
            }
            key = candidate;
        };
        self.settle()?;
        Ok(Some((after, consumed)))
    }

    #[cfg(feature = "reorder-steps")]
    fn move_row(&self, down: bool) -> Option<(u32, u32, exact_motion::gesture::GestureCommitKind)> {
        use exact_core_engine::ReorderPart as Part;
        use exact_motion::gesture::{ReorderSlot, ReorderStepAction};

        if self.stale() || self.pointer_pressed() || !self.companion.open_modals.is_empty() {
            return None;
        }
        let control = self.focused_control()?;
        let grip = self.live_focus()?;
        if self.inert(grip) || self.editable(grip) || control.pointer_ignored {
            return None;
        }
        let parts = self.reorders();
        let (list, row) = parts.iter().find_map(|part| match part {
            Part::Handle {
                node,
                list,
                row,
                disabled: false,
                ..
            } if *node == grip => Some((*list, *row)),
            _ => None,
        })?;
        let (id, count) = parts.iter().find_map(|part| match part {
            Part::List {
                node,
                id,
                count,
                group,
                ..
            } if *node == list && group.is_empty() => Some((id.clone(), *count)),
            _ => None,
        })?;
        let scroll = self
            .presented()?
            .scrollers
            .iter()
            .find(|p| p.node == list)?;
        let port = scroll.port;
        if control
            .rect
            .intersect(control.clip)
            .intersect(port)
            .is_empty()
        {
            return None;
        }
        let mut slots = Vec::new();
        for part in parts {
            if let Part::Row {
                list: owner,
                node,
                index,
                key,
            } = part
            {
                if owner == list {
                    let layout = &self.snapshot.item(node)?.node;
                    slots.push(ReorderSlot {
                        row_node: node.into(),
                        logical_index: index as usize,
                        key,
                        y: layout.y.into(),
                        height: layout.height.into(),
                    });
                }
            }
        }
        slots.sort_unstable_by_key(|slot| slot.logical_index);
        let action = if down {
            ReorderStepAction::MoveDown
        } else {
            ReorderStepAction::MoveUp
        };
        let kind = action.in_list(&id, count as usize, &slots, row.into())?;
        Some((list, self.snapshot.item(list)?.node.generation, kind))
    }

    /// A keyboard key (`KeyboardEvent.key`) and its modifiers act on the presented frame.
    /// An open menu takes Escape, Browser Back and Alt+Left before these steps.
    ///
    /// 1. A shown button whose `aria-keyshortcuts` names the chord takes it, and is
    ///    pressed unless it is disabled or the key is a repeat. While a field has focus,
    ///    only Escape or a chord with Control or Meta can trigger a button shortcut.
    /// 2. The page's `keydown` handlers hear it, and one that calls `preventDefault()`
    ///    keeps it.
    /// 3. With reorder steps enabled, Ctrl+Up or Ctrl+Down moves a focused handle's row.
    /// 4. The key does what it does on the web. Tab moves the focus to the next stop and
    ///    Shift+Tab to the one before. A key that types joins a focused field's text, and
    ///    Backspace takes its last character. Enter and Space press a focused control.
    ///    Escape dismisses an open dialog. The Back key, and Alt with the left arrow, go
    ///    one step back. The arrows, Page Up, Page Down, Home and End scroll.
    pub fn stroke(&mut self, name: &str, held: Held, repeat: bool) -> Result<After, String> {
        #[cfg(feature = "slider")]
        if self.slider_key(name, held, repeat)? {
            return Ok(self.after());
        }
        #[cfg(feature = "toggles")]
        if self.choice_key(name, held)? {
            return Ok(self.after());
        }
        let back = name == "BrowserBack" || (name == "ArrowLeft" && held.alt && !held.control);
        if (back || name == "Escape") && self.menu_back(repeat) {
            return Ok(self.after());
        }
        let field = |host: &Self| host.live_focus().filter(|&focus| host.editable(focus));
        let typed = field(self).is_some() && name != "Escape" && !(held.control || held.meta);
        let modifier = matches!(name, "Shift" | "Control" | "Alt" | "Meta");
        // Reordering checks the displayed frame before we request a focus repaint.
        let reveal = !modifier && !std::mem::replace(&mut self.ring, true);
        if self.heard(name, held, repeat, typed)? || modifier {
            self.stale |= reveal;
            return Ok(self.after());
        }
        #[cfg(feature = "reorder-steps")]
        if held.control
            && !held.alt
            && !held.shift
            && !held.meta
            && !repeat
            && matches!(name, "ArrowUp" | "ArrowDown")
        {
            if let Some((list, generation, step)) = self.move_row(name == "ArrowDown") {
                self.gesture(list, generation, step)?;
                return Ok(self.after());
            }
        }
        self.stale |= reveal;
        if name == "Tab" && held.types() {
            self.tab(held.shift);
        } else if back || name == "Escape" {
            // Escape is an open dialog's. Back at the first screen has no step to take,
            // and a window stays open: only a keypad's Back asks the system to leave.
            if !repeat && (back || !self.companion.open_modals.is_empty()) {
                self.back()?;
            }
        } else if let Some(field) = field(self).filter(|_| held.types()) {
            self.edit(field, name);
        } else if matches!(name, "Enter" | " ") && held.types() {
            if let Some(focus) = self.live_focus().filter(|_| !repeat) {
                self.press(focus)?;
            }
        } else if held.types() && !held.shift {
            let line = font::LINE as f32;
            match name {
                "ArrowDown" => self.scroll_by(|_| line),
                #[cfg(feature = "pointing")]
                "ArrowRight" => self.pan_by(line),
                #[cfg(feature = "pointing")]
                "ArrowLeft" => self.pan_by(-line),
                "ArrowUp" => self.scroll_by(|_| -line),
                "PageDown" => self.scroll_by(|port| (port - line).max(line)),
                "PageUp" => self.scroll_by(|port| -(port - line).max(line)),
                "End" => self.scroll_by(|_| f32::INFINITY),
                "Home" => self.scroll_by(|_| f32::NEG_INFINITY),
                _ => {}
            }
        }
        self.settle()?;
        Ok(self.after())
    }

    /// Tab: the focus moves to the next stop in the page's order, or with `back` to the
    /// one before, and from the last around to the first. From a focus that is no stop it
    /// goes on from that node's place in the page.
    fn tab(&mut self, back: bool) {
        let order = self.snapshot.all_reading_order();
        let place = |node: u32| order.iter().position(|&other| other == node);
        let mut stops: Vec<(usize, u32)> = self
            .stops(true)
            .iter()
            .filter_map(|&(node, _)| Some((place(node)?, node)))
            .collect();
        stops.sort_unstable();
        let from = self.focus.and_then(place);
        let next = match (from, back) {
            (Some(from), false) => stops.iter().find(|stop| stop.0 > from).or(stops.first()),
            (Some(from), true) => stops.iter().rfind(|stop| stop.0 < from).or(stops.last()),
            (None, false) => stops.first(),
            (None, true) => stops.last(),
        };
        if let Some(&(_, next)) = next {
            self.focus_by_key(next);
        }
    }

    /// Type a key into `field`, at the end of its text: a key that types a character adds
    /// it, and Backspace takes the last away.
    fn edit(&mut self, field: u32, name: &str) {
        let mut text = field_value(&self.snapshot, &self.companion, &self.typed, field).to_string();
        let mut characters = name.chars();
        match (characters.next(), characters.next()) {
            (Some(character), None) => text.push(character),
            _ if name == "Backspace" && text.pop().is_some() => {}
            _ => return,
        }
        self.type_text(field, text);
    }
}
