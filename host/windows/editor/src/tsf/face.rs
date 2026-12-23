//! A field keeps its author's type while the editor is over it (LLP 1271.002 D1).
use super::{caret, format::Format, text_change, History, Store};
use crate::{Document, Field};
use std::cell::RefMut;
use windows::Win32::Graphics::DirectWrite::*;
use windows_core::{Result, PCWSTR};

/// One font and one uniform line box, in layout units.
#[derive(Clone, Copy, PartialEq)]
pub struct Typeface {
    pub family: PCWSTR,
    pub size: f32,
    pub weight: i32,
    pub italic: bool,
    pub spacing: f32,
    pub tabular: bool,
    pub height: f32,
    pub baseline: f32,
}

impl Typeface {
    pub(super) unsafe fn format(&self, factory: &IDWriteFactory, scale: f32) -> Result<Format> {
        let text = factory.CreateTextFormat(
            self.family,
            None,
            DWRITE_FONT_WEIGHT(self.weight),
            if self.italic {
                DWRITE_FONT_STYLE_ITALIC
            } else {
                DWRITE_FONT_STYLE_NORMAL
            },
            DWRITE_FONT_STRETCH_NORMAL,
            self.size * scale,
            windows_core::w!(""),
        )?;
        text.SetLineSpacing(
            DWRITE_LINE_SPACING_METHOD_UNIFORM,
            self.height * scale,
            self.baseline * scale,
        )?;
        Ok(Format {
            text,
            spacing: self.spacing * scale,
            tabular: self.tabular,
        })
    }
}

/// A field's state while another field has the editor.
pub struct Parked {
    document: Document,
    history: Option<History>,
}

impl Parked {
    pub fn new(field: Field, text: &str) -> std::result::Result<Self, crate::Refused> {
        let mut document = Document::new(field, 0, text)?;
        document.select(document.units()..document.units())?;
        Ok(Self {
            document,
            history: None,
        })
    }
}

impl Store {
    pub fn typeface(&self) -> Option<Typeface> {
        self.typeface.get()
    }

    pub fn set_typeface(&self, face: Option<Typeface>) -> Result<()> {
        if self.typeface.replace(face) != face {
            self.request_repaint()?;
            self.invalidate_layout();
        }
        Ok(())
    }

    /// Take the text and its undo history. The store is empty afterwards.
    pub fn park(&self) -> Result<Parked> {
        self.begin_host_action()?;
        self.stop_group();
        let mut document = self.document.borrow_mut();
        let empty = Document::new(document.field, 0, "").map_err(super::position)?;
        let mut history = self.history.take();
        if let Some(history) = &mut history {
            history.saved = [None, None];
        }
        Ok(Parked {
            document: std::mem::replace(&mut *document, empty),
            history,
        })
    }

    pub fn resume(&self, parked: Parked) {
        self.document.replace(parked.document);
        self.history.replace(parked.history);
    }

    /// Show the app's text in place of the person's, with a new undo history.
    /// Drain the edits first. False means that a text service is still writing.
    pub fn rewrite(&self, text: &str, caret_at: usize) -> Result<bool> {
        if self.edit_target().is_none() || self.has_pending_edits() {
            return Ok(false);
        }
        self.finish_appends()?;
        let change = {
            let mut doc: RefMut<'_, Document> = self.document.borrow_mut();
            let units = doc.units();
            let limit = std::mem::replace(&mut doc.limit, i32::MAX as usize);
            let edit = doc.replace(0..units, text);
            doc.limit = limit;
            let edit = edit.map_err(super::position)?;
            doc.select(caret_at..caret_at).map_err(super::position)?;
            edit.map(|_| text_change(&(0..units), doc.units()))
        };
        if let Some(history) = self.history.borrow_mut().as_mut() {
            *history = History::default();
        }
        self.place_caret(caret());
        self.notify(change, true)?;
        self.request_repaint()?;
        Ok(true)
    }
}
