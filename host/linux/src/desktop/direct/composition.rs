//! One text input per seat. Each editor owns a distinct range of commit
//! serials. Only committed text crosses to the application worker.
use super::*;
use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_v3::{
    ChangeCause, ContentHint, ContentPurpose, Event, ZwpTextInputV3,
};

fn surrounding(value: &str, cursor: usize, anchor: usize) -> (&str, i32, i32) {
    const LIMIT: usize = 4000;
    let span = cursor.abs_diff(anchor);
    if span > LIMIT {
        return ("", 0, 0);
    }
    let start = cursor.min(anchor).saturating_sub((LIMIT - span) / 2);
    let start = value.ceil_char_boundary(start.min(value.len().saturating_sub(LIMIT)));
    let end = value.floor_char_boundary((start + LIMIT).min(value.len()));
    let text = &value[start..end];
    if text.contains('\0') {
        return ("", 0, 0);
    }
    (text, (cursor - start) as i32, (anchor - start) as i32)
}

#[derive(Default)]
pub(super) struct History {
    entries: std::collections::VecDeque<Change>,
    position: usize,
    pub(super) typing: bool,
}

struct Change {
    start: usize,
    removed: String,
    inserted: String,
    before: (usize, usize),
    after: (usize, usize),
}

impl History {
    pub(super) fn retained(&self) -> bool {
        !self.entries.is_empty()
    }
    fn record(&mut self, change: Change, typing: bool) {
        self.entries.truncate(self.position);
        if let Some(last) = self.entries.back_mut().filter(|last| {
            self.typing
                && typing
                && change.removed.is_empty()
                && last.after == change.before
                && last.start + last.inserted.len() == change.start
        }) {
            last.inserted.push_str(&change.inserted);
            last.after = change.after;
        } else {
            self.entries.push_back(change);
        }
        self.typing = typing;
        let cost = |c: &Change| c.removed.len() + c.inserted.len();
        let mut bytes = self.entries.iter().map(cost).sum::<usize>();
        while self.entries.len() > 64 || bytes > 8 * 1024 * 1024 {
            bytes -= cost(&self.entries.pop_front().unwrap());
        }
        self.position = self.entries.len();
    }
}
impl Editor {
    pub(super) fn replay(&mut self, redo: bool) -> bool {
        let h = &mut self.history;
        h.typing = false;
        let index = if redo {
            h.position
        } else {
            h.position.wrapping_sub(1)
        };
        let Some(c) = h.entries.get(index) else {
            return false;
        };
        let (length, text, selection) = if redo {
            (c.removed.len(), &c.inserted, c.after)
        } else {
            (c.inserted.len(), &c.removed, c.before)
        };
        self.value.replace_range(c.start..c.start + length, text);
        (self.anchor, self.cursor) = selection;
        h.position = index + usize::from(redo);
        self.reset = true;
        true
    }

    // For a deletion key the range can extend beyond the original caret.
    // The two input-method byte counts exclude the selection.
    pub(super) fn replace(
        &mut self,
        delete: (u32, u32),
        commit: Option<&str>,
        keys: Option<(usize, usize)>,
    ) -> bool {
        self.compose.cancel();
        let (anchor, cursor) = keys.unwrap_or((self.anchor, self.cursor));
        let (before, after) = (delete.0 as usize, delete.1 as usize);
        let left = cursor.min(anchor);
        let right = cursor.max(anchor);
        if delete != (0, 0) {
            let (window, a, b) = surrounding(&self.value, left, right);
            if before > a as usize || after > window.len() - b as usize {
                return false;
            }
        } else if commit.is_none() {
            return false;
        }
        let start = left - before;
        let end = right + after;
        if !self.value.is_char_boundary(start) || !self.value.is_char_boundary(end) {
            return false;
        }
        let previous = (self.anchor, self.cursor);
        let text = if let Some(text) = commit {
            let text = text.split(['\r', '\n']).next().unwrap_or_default();
            self.cursor = start + text.len();
            self.anchor = self.cursor;
            text
        } else {
            self.cursor -= before;
            self.anchor -= before;
            &self.value[left..right]
        };
        if self.value[start..end] != *text {
            let change = Change {
                start,
                removed: self.value[start..end].to_owned(),
                inserted: text.to_owned(),
                before: previous,
                after: (self.anchor, self.cursor),
            };
            let typing = keys.is_some() && !text.is_empty();
            self.value.replace_range(start..end, &change.inserted);
            self.history.record(change, typing);
        }
        true
    }
}

#[derive(Default)]
struct Batch {
    commit: Option<String>,
    delete: (u32, u32),
    mark: Option<Mark>,
}

pub(super) struct Mark {
    pub(super) text: String,
    begin: i32,
    end: i32,
}

impl Mark {
    pub(super) fn key(&self) -> (&str, i32, i32) {
        (&self.text, self.begin, self.end)
    }
}

pub(super) struct Method {
    object: ZwpTextInputV3,
    entered: bool,
    serial: u32,
    waiting: bool,
    from_method: bool,
    sent: Option<(String, i32, i32, Rect)>,
    batch: Batch,
    active: Option<u64>,
    since: u32,
}

impl Method {
    pub fn new(object: ZwpTextInputV3) -> Self {
        Self {
            object,
            entered: false,
            serial: 0,
            waiting: false,
            from_method: false,
            sent: None,
            batch: Batch::default(),
            active: None,
            since: 0,
        }
    }

    fn commit(&mut self) {
        self.object.commit();
        self.serial = self.serial.wrapping_add(1);
    }

    fn clear(&mut self) {
        self.batch = Batch::default();
        self.active = None;
        self.sent = None;
        self.waiting = false;
        self.from_method = false;
    }

    pub fn sync(&mut self, mut editor: Option<&mut Editor>) {
        if !self.entered {
            return;
        }
        let session = editor.as_ref().map(|e| e.session);
        let reset = editor
            .as_mut()
            .is_some_and(|e| std::mem::take(&mut e.reset));
        if self.active.is_some() && (self.active != session || reset) {
            self.object.disable();
            self.commit();
            self.clear();
        }
        let Some(e) = editor.filter(|_| !self.waiting) else {
            return;
        };
        let caret = e.caret.get();
        let (text, cursor, anchor) = surrounding(&e.value, e.cursor, e.anchor);
        if let Some((old, prev, other, rect)) = &self.sent {
            if (old.as_str(), *prev, *other, *rect) == (text, cursor, anchor, caret) {
                self.from_method = false;
                return;
            }
        } else {
            self.active = session;
            self.since = self.serial.wrapping_add(1);
            self.object.enable();
            self.object
                .set_content_type(ContentHint::empty(), ContentPurpose::Normal);
        }
        if !std::mem::take(&mut self.from_method) {
            self.object.set_text_change_cause(ChangeCause::Other);
        }
        self.object
            .set_surrounding_text(text.to_owned(), cursor, anchor);
        self.object
            .set_cursor_rectangle(caret.x, caret.y, caret.w, caret.h);
        self.commit();
        self.sent = Some((text.to_owned(), cursor, anchor, caret));
    }
}

impl Editor {
    pub fn cancel_mark(&mut self) -> bool {
        self.compose.cancel();
        if self.mark.take().is_some() {
            self.reset = true;
            true
        } else {
            false
        }
    }

    // The layout is a temporary projection. Keep selection and stored text
    // intact until the input method commits or cancels the composition.
    pub fn layout_text(&self, label: &pango::Layout) -> (usize, usize, bool) {
        let Some(mark) = self.mark.as_ref() else {
            label.set_text(&self.value);
            return (self.cursor, self.anchor, true);
        };
        let left = self.cursor.min(self.anchor);
        let mut text = self.value.clone();
        text.replace_range(left..self.cursor.max(self.anchor), &mark.text);
        label.set_text(&text);
        let attrs = label
            .attributes()
            .and_then(|a| a.copy())
            .unwrap_or_default();
        let mut line: pango::Attribute =
            pango::AttrInt::new_underline(pango::Underline::Single).into();
        line.set_start_index(left as u32);
        line.set_end_index((left + mark.text.len()) as u32);
        attrs.insert(line);
        label.set_attributes(Some(&attrs));
        if mark.begin == -1 && mark.end == -1 {
            return (left, left, false);
        }
        let offset = |i: i32| {
            let i = i as usize;
            left + if mark.text.is_char_boundary(i) {
                i
            } else {
                mark.text.len()
            }
        };
        (offset(mark.begin), offset(mark.end), true)
    }
}

fn in_session(first: u32, last: u32, event: u32) -> bool {
    last.wrapping_sub(event) <= last.wrapping_sub(first)
}

impl Model {
    pub(super) fn commit_text(&mut self, delete: (u32, u32), text: Option<&str>) {
        if self
            .editor
            .as_mut()
            .is_some_and(|e| e.replace(delete, text, None))
        {
            self.send_edit();
        }
    }
}

impl Method {
    pub fn receive(&mut self, host: &mut Model, event: Event) {
        if matches!(event, Event::Enter { .. } | Event::Leave { .. }) {
            self.entered = matches!(event, Event::Enter { .. });
            self.clear();
            if let Some(e) = &mut host.editor {
                e.compose.cancel();
                host.dirty |= e.mark.take().is_some();
            }
            return;
        }
        let Some(e) = host
            .editor
            .as_mut()
            .filter(|e| self.active == Some(e.session) && !e.reset)
        else {
            return;
        };
        match event {
            Event::CommitString { text } => self.batch.commit = text,
            Event::DeleteSurroundingText {
                before_length,
                after_length,
            } => self.batch.delete = (before_length, after_length),
            Event::PreeditString {
                text,
                cursor_begin,
                cursor_end,
            } => {
                self.batch.mark = text.filter(|s| !s.is_empty()).map(|text| Mark {
                    text,
                    begin: cursor_begin,
                    end: cursor_end,
                });
            }
            Event::Done { serial } => {
                // Apply an older batch in order, but wait for a matching
                // serial before sending the next surrounding text.
                let batch = std::mem::take(&mut self.batch);
                if !in_session(self.since, self.serial, serial) {
                    return;
                }
                self.waiting = serial != self.serial;
                host.dirty |= e.mark.is_some() || batch.mark.is_some();
                e.mark = batch.mark;
                self.from_method = true;
                host.commit_text(batch.delete, batch.commit.as_deref());
            }
            _ => {}
        }
    }
}

#[cfg(test)]
#[path = "composition_tests.rs"]
mod tests;
