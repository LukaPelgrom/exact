//! A native text field keeps its own draft, history and text service binding.
pub mod admit;
use crate::{Display, Host, Input, Message, Sources, Targets};
use display::{host::TerminalNodeMeta, Rect};
use exact_scene::{flag, Kind};
use exact_windows_editor::{Edit, Field};
use std::sync::{atomic::Ordering, Arc};

#[cfg(windows)]
mod control;
#[cfg(windows)]
pub use control::{wheel_lines, Control, FieldHost};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keyboard {
    Text,
    Digits,
    Decimal,
    Email,
    Tel,
    Url,
    Search,
}

impl Keyboard {
    pub fn parse(mode: &str) -> Result<Self, String> {
        match mode.to_ascii_lowercase().as_str() {
            "text" => Ok(Self::Text),
            "numeric" | "number" => Ok(Self::Digits),
            "decimal" => Ok(Self::Decimal),
            "email" => Ok(Self::Email),
            "tel" => Ok(Self::Tel),
            "url" => Ok(Self::Url),
            "search" => Ok(Self::Search),
            _ => Err("use text, numeric, decimal, email, tel, url or search for inputmode".into()),
        }
    }
}

#[derive(Clone)]
pub struct Face {
    pub field: Field,
    pub area: Rect,
    pub label: String,
    pub placeholder: Option<(String, u32)>,
    /// Dark field and text colours in RGBA order. None uses the normal editor.
    pub colors: Option<(u32, u32)>,
    pub read_only: bool,
    pub spellcheck: bool,
    pub secure: bool,
    pub multiline: bool,
    pub markdown: bool,
    pub submit: bool,
    pub max_length: Option<u32>,
    pub keyboard: Option<Keyboard>,
    pub initial: Arc<str>,
}

impl Face {
    /// Describe one mounted field. Preserve the initial text across later frames.
    pub fn project(
        snap: &exact_scene::Snapshot,
        meta: &TerminalNodeMeta,
        node: u32,
        area: Rect,
        initial: Arc<str>,
        keyboard: Option<Keyboard>,
    ) -> Self {
        let row = snap.item(node).unwrap().node;
        let prefs = meta.preferences.as_deref();
        let color = prefs
            .and_then(|p| p.placeholder_colour)
            .map_or(0x58697aff, |pair| pair[0]);
        let read_only = prefs.is_some_and(|p| p.read_only);
        Self {
            field: Field {
                session: snap.header.session,
                generation: row.generation.into(),
                node,
            },
            initial,
            keyboard,
            area,
            label: snap.name(node).unwrap_or_default(),
            colors: None,
            placeholder: meta
                .placeholder
                .as_ref()
                .filter(|s| !s.is_empty())
                .map(|s| (s.clone(), color)),
            read_only,
            spellcheck: !meta.secure
                && !read_only
                && prefs.is_some_and(|p| p.spellcheck == Some(true)),
            secure: meta.secure,
            markdown: meta.markup_markdown,
            submit: meta.has_submit,
            max_length: prefs.and_then(|p| p.max_length),
            multiline: row.flags & flag::FIELDMULTILINE != 0,
        }
    }
}

pub(crate) enum Event {
    Edit(Edit),
    Submit(Field, u64, u64),
}

pub(crate) struct Entry {
    face: Face,
    accepted: u64,
}

impl Entry {
    pub(crate) fn mount<C: Sources>(host: &Host<C>) -> Result<Self, String> {
        let snap = host.snapshot();
        let node = snap
            .reading_order()
            .into_iter()
            .find(|&id| {
                snap.item(id)
                    .is_some_and(|i| Kind::of(i.node.kind) == Some(Kind::Field))
            })
            .ok_or("the input must be present at startup")?;
        let meta = &host.companion().nodes[&node];
        let mode = meta
            .preferences
            .as_ref()
            .and_then(|p| p.input_mode.as_deref());
        let initial = host.field_text(node);
        let face = Face::project(
            snap,
            meta,
            node,
            Rect::default(),
            Arc::from(initial),
            mode.map(Keyboard::parse).transpose()?,
        );
        let max = face
            .max_length
            .filter(|n| (1..=4096).contains(n))
            .ok_or("set maxlength between 1 and 4096 on the input")?;
        let flags = snap.item(node).unwrap().node.flags;
        if flags & (flag::EDITABLE | flag::DISABLED) != flag::EDITABLE
            || face.secure
            || face.read_only
            || initial.contains(['\0', '\r'])
            || initial.encode_utf16().count() > max as usize
        {
            return Err("use an editable field within maxlength and LF line endings".into());
        }
        if face.label.trim().is_empty() {
            return Err("label the input with aria-label".into());
        }
        Ok(Self { face, accepted: 0 })
    }

    pub(crate) fn matches<C: Sources>(&self, host: &Host<C>, node: u32) -> bool {
        let field = self.face.field;
        let snap = host.snapshot();
        node == field.node
            && snap.header.session == field.session
            && snap
                .item(node)
                .is_some_and(|i| u64::from(i.node.generation) == field.generation)
    }

    pub(crate) fn node(&self) -> u32 {
        self.face.field.node
    }

    pub(crate) fn focused<C: Sources>(&self, host: &Host<C>) -> bool {
        host.focus() == Some(self.face.field.node)
    }

    pub(crate) fn deliver<C: Sources>(
        &mut self,
        host: &mut Host<C>,
        event: Event,
        shown: u64,
    ) -> Result<(), String> {
        let (field, displayed) = match &event {
            Event::Edit(edit) => (edit.field, edit.displayed),
            Event::Submit(field, displayed, _) => (*field, *displayed),
        };
        if field != self.face.field
            || displayed == 0
            || displayed > shown
            || !self.matches(host, field.node)
        {
            return Ok(());
        }
        let edit = match event {
            Event::Edit(edit) => edit,
            Event::Submit(_, _, revision) => {
                if self.face.submit && self.focused(host) && revision == self.accepted {
                    host.submit(field.node)?;
                }
                return Ok(());
            }
        };
        if edit.revision != self.accepted + 1 {
            return Err("out of order input edit".into());
        }
        let mut units: Vec<_> = host.field_text(field.node).encode_utf16().collect();
        let range = edit.replaced;
        let limit = self.face.max_length.unwrap() as usize;
        if units.get(range.clone()).is_none()
            || edit.inserted.contains(['\r', '\0'])
            || (!self.face.multiline && edit.inserted.contains('\n'))
            || units.len() - range.len() + edit.inserted.encode_utf16().count() > limit
        {
            return Err("invalid text field edit".into());
        }
        units.splice(range, edit.inserted.encode_utf16());
        let value = String::from_utf16(&units).map_err(|_| "input edit splits a character")?;
        host.enter(field.node, value)?;
        self.accepted = edit.revision;
        Ok(())
    }
}

impl Targets {
    /// Capture an edit on its owning window. The live field supplies the frame it saw.
    pub fn edit(&self, edit: Edit) -> Message {
        let mut message = self.capture(Input::Tick);
        message.field = Some(Event::Edit(edit));
        message
    }

    /// Capture Enter after flushing edits through this draft revision.
    pub fn submit(&self, field: Field, displayed: u64, revision: u64) -> Message {
        let mut message = self.capture(Input::Tick);
        message.field = Some(Event::Submit(field, displayed, revision));
        message
    }
}

impl<C: Sources> Display<C> {
    /// Get the input's initial draft and current bounds after presentation.
    pub fn input_face(&self) -> Option<(Face, u64)> {
        let mut face = self.view.entry.as_ref()?.face.clone();
        let painted = self.host.presented()?;
        let target = painted
            .controls
            .iter()
            .find(|c| c.node == face.field.node)?;
        face.area = target.rect.intersect(target.clip);
        face.colors = self.host.dark_field_colors(face.field.node);
        Some((face, self.view.targets.version.load(Ordering::Acquire)))
    }
}
