//! Any number of fields, of which the window edits one (LLP 1271.002).
//!
//! This is the engine thread's half. The window's half is `win32/forms.rs`.
use crate::{
    field::{Event, Face, Keyboard},
    Host, Input, Sources, Targets,
};
use display::{host::Editor, Rect};
use exact_windows_editor::{
    draft::{Ledger, Published, Sent},
    Field,
};
use std::{borrow::Cow, collections::HashMap, sync::Arc};

/// The text a field holds when its author sets no limit.
pub const MOST: usize = 1 << 20;

/// The font and line box of a field's text, as the painter resolves them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    pub family: u16,
    pub size: f32,
    pub weight: u16,
    pub italic: bool,
    pub spacing: f32,
    pub tabular: bool,
    pub line_height: Option<f32>,
}

/// What the window needs to edit the focused field in the frame just shown.
#[derive(Clone, PartialEq)]
pub struct Active {
    /// The area is the text's box in client pixels.
    pub face: Face,
    pub style: Style,
    pub published: Published,
    /// The visible part of the field's border box. A press on its padding
    /// moves the caret.
    pub outer: Rect,
    /// The part of the area that scroll ports and the window leave visible.
    pub clip: Rect,
    /// What the frame draws over the field.
    pub covers: Vec<Rect>,
}

#[derive(Clone, PartialEq, Default)]
pub struct Shown {
    /// The fields on the page. The window drops the state of any other.
    pub mounted: Arc<[Field]>,
    pub active: Option<Active>,
}

struct Form {
    field: Field,
    ledger: Ledger,
}

#[derive(Default)]
pub(crate) struct Forms {
    fields: HashMap<u32, Form>,
    mounted: Arc<[Field]>,
    revision: Option<(u64, u64)>,
    focus: Option<Editor>,
    serial: u64,
}

impl Forms {
    /// Follow the applied revision: who is mounted, what the app wrote and
    /// where the focus went. Call it before each frame is painted.
    pub fn follow<C: Sources>(&mut self, host: &mut Host<C>) -> Result<(), String> {
        // Leaving a field can commit its value, which can change the page.
        for _ in 0..8 {
            self.read(host);
            let left = host.take_native_blur().map(|editor| editor.node);
            if left.is_some() && left == host.focus() {
                host.set_focus(None);
            }
            let next = host.focused_field().and_then(|node| {
                let generation = host.snapshot().item(node)?.node.generation;
                Some((node, generation))
            });
            if next == self.focus.map(|f| (f.node, f.generation)) {
                break;
            }
            if let Some(old) = self.focus.take() {
                host.editor_focus(old, false)?;
            }
            if let Some((node, generation)) = next {
                self.serial += 1;
                let editor = Editor {
                    node,
                    generation,
                    serial: self.serial,
                };
                self.focus = Some(editor);
                host.editor_focus(editor, true)?;
            }
        }
        Ok(())
    }

    fn read<C: Sources>(&mut self, host: &mut Host<C>) {
        let header = &host.snapshot().header;
        let (session, revision) = (header.session, header.revision);
        if self.revision.replace((session, revision)) == Some((session, revision)) {
            return;
        }
        let mut mounted = Vec::new();
        let mut focus = None;
        for node in host.mounted_fields() {
            let Some(item) = host.snapshot().item(node) else {
                continue;
            };
            let field = Field {
                session,
                generation: item.node.generation.into(),
                node,
            };
            mounted.push(field);
            // An input holds one line, so it drops line breaks as HTML does.
            let line = host.given_value(node).map(one_line);
            let given = line.as_deref();
            match self.fields.get_mut(&node).filter(|f| f.field == field) {
                Some(form) => form.ledger.observe(given),
                None => {
                    let ledger = Ledger::new(given);
                    self.fields.insert(node, Form { field, ledger });
                    let meta = host.companion().nodes.get(&node);
                    let wants = meta.and_then(|m| m.preferences.as_ref());
                    if wants.is_some_and(|p| p.autofocus) {
                        focus = focus.or(Some(node));
                    }
                }
            }
            // The page can publish a value that is older than the person's text.
            host.show_draft(node, self.fields[&node].ledger.text());
        }
        self.fields.retain(|_, form| mounted.contains(&form.field));
        if *self.mounted != *mounted {
            self.mounted = mounted.into();
        }
        if host.focus().is_none() && focus.is_some() {
            host.set_focus(focus);
        }
    }

    /// Apply what the window sent. Some is a key for the page itself.
    pub fn deliver<C: Sources>(
        &mut self,
        host: &mut Host<C>,
        event: Event,
    ) -> Result<Option<Input>, String> {
        let form = |field: Field| {
            let form = self.fields.get(&field.node);
            form.filter(|f| f.field == field)
        };
        match event {
            Event::Draft(sent) => self.edit(host, sent)?,
            Event::Submit(field, _, revision) => {
                let current = form(field).is_some_and(|f| f.ledger.applied() == revision);
                if current && host.focused_field() == Some(field.node) {
                    host.submit(field.node)?;
                }
            }
            Event::Route(field, input) if form(field).is_some() => {
                let focused = host.focus() == Some(field.node);
                if focused && matches!(input, Input::Stroke(..)) {
                    return Ok(Some(input));
                }
            }
            _ => (),
        }
        Ok(None)
    }

    /// Write a field for the person, as a screen reader or a tool does.
    #[cfg(feature = "semantics")]
    pub fn write<C: Sources>(
        &mut self,
        host: &mut Host<C>,
        node: u32,
        text: String,
    ) -> Result<(), String> {
        self.read(host);
        let limit = limit(host, node);
        let Some(form) = self.fields.get_mut(&node) else {
            return Ok(());
        };
        if text.contains(['\0', '\r', '\n']) || text.encode_utf16().count() > limit {
            return Ok(());
        }
        let meta = host.companion().nodes.get(&node);
        let prefs = meta.and_then(|m| m.preferences.as_ref());
        if prefs.is_some_and(|p| p.read_only) {
            return Ok(());
        }
        form.ledger.replace(&text);
        host.enter(node, text)?;
        self.read(host);
        Ok(())
    }

    #[cfg(feature = "semantics")]
    pub fn text(&self, node: u32) -> Option<&str> {
        self.fields.get(&node).map(|form| form.ledger.text())
    }

    fn edit<C: Sources>(&mut self, host: &mut Host<C>, sent: Sent) -> Result<(), String> {
        let node = sent.field.node;
        // An answer that arrived first can have written the field.
        self.read(host);
        let limit = limit(host, node).max(sent.text.len().min(MOST));
        let Some(form) = self
            .fields
            .get_mut(&node)
            .filter(|f| f.field == sent.field && f.ledger.fresh(&sent))
        else {
            return Ok(());
        };
        if sent.text.contains(['\0', '\r', '\n']) || sent.text.encode_utf16().count() > limit {
            return Err("invalid text field edit".into());
        }
        form.ledger.take(&sent);
        host.enter(node, sent.text)?;
        host.reveal_field(node);
        self.read(host);
        Ok(())
    }

    /// Describe the editor for the frame that `host` has just presented.
    pub fn publish<C: Sources>(&self, host: &Host<C>, shown: (u32, u32)) -> Shown {
        Shown {
            mounted: self.mounted.clone(),
            active: self
                .focus
                .and_then(|editor| self.active(host, editor.node, shown)),
        }
    }

    fn active<C: Sources>(&self, host: &Host<C>, node: u32, shown: (u32, u32)) -> Option<Active> {
        let form = self.fields.get(&node)?;
        let (area, clip) = host.field_box(node)?;
        let grid = display::frame::Grid::new(host.size(), shown);
        let controls = &host.presented()?.controls;
        let outer = controls.iter().find(|c| c.node == node)?;
        let area = grid.rect(area);
        // The focus mark is inside the field's edge, over any padding too thin for it.
        let mark = grid
            .rect(outer.rect)
            .inset([(3. * grid.scale().1).ceil() as i32; 4]);
        let clip = grid.rect(clip).intersect(area).intersect(mark);
        let meta = host.companion().nodes.get(&node)?;
        let published = form.ledger.publish();
        let mode = meta.preferences.as_ref();
        let keyboard = mode.and_then(|p| Keyboard::parse(p.input_mode.as_deref()?).ok());
        let text: Arc<str> = published.text.as_str().into();
        let mut face = Face::project(host.snapshot(), meta, node, area, text, keyboard);
        let palette = host.palette_at(node);
        if let Some((_, colour)) = &mut face.placeholder {
            let hint = mode.and_then(|p| p.placeholder_colour);
            *colour = palette.hint(hint);
        }
        face.max_length = Some(limit(host, node) as u32);
        let covers = host.presented()?.covers.as_ref();
        // The editor is opaque. It takes the colour that the frame has under it.
        let paper = covers.and_then(|c| c.paper).map(|argb| argb << 8 | 255);
        face.colors = Some((paper.unwrap_or(palette.canvas()), host.text_ink(node)));
        let facts = meta.paragraph.unwrap_or_default();
        Some(Active {
            face,
            style: Style {
                family: facts.family,
                size: if facts.size > 0. { facts.size } else { 16. },
                weight: if facts.weight > 0 { facts.weight } else { 400 },
                italic: meta.font_slant != 0,
                spacing: facts.spacing,
                tabular: facts.numeric != 0,
                line_height: facts.line_height,
            },
            published,
            outer: grid.rect(outer.rect.intersect(outer.clip)),
            clip,
            covers: covers.map_or_else(Vec::new, |c| {
                c.above.iter().map(|&r| grid.rect(r)).collect()
            }),
        })
    }
}

fn one_line(text: &str) -> Cow<'_, str> {
    const BREAKS: [char; 3] = ['\0', '\r', '\n'];
    match text.contains(BREAKS) {
        true => text.replace(BREAKS, "").into(),
        false => text.into(),
    }
}

fn limit<C: Sources>(host: &Host<C>, node: u32) -> usize {
    let meta = host.companion().nodes.get(&node);
    let prefs = meta.and_then(|m| m.preferences.as_ref());
    prefs
        .and_then(|p| p.max_length)
        .map_or(MOST, |n| (n as usize).min(MOST))
}

impl Targets {
    /// The whole text of a field after one change.
    pub fn draft(&self, sent: Sent) -> crate::Message {
        let mut message = self.capture(Input::Tick);
        message.field = Some(Event::Draft(sent));
        message
    }

    /// A key that the editor and its text service left to the page.
    pub fn field_key(
        &self,
        field: Field,
        key: &'static str,
        held: crate::Held,
        repeat: bool,
    ) -> crate::Message {
        self.route(field, Input::Stroke(key, held, repeat))
    }
}
