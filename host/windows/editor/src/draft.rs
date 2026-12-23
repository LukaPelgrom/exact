//! One field that a person and the app both write (LLP 1271.002 D3).
//!
//! [`Draft`] stays with the editor and [`Ledger`] with the engine. An edit
//! carries the whole text and the last app write its author had seen, so
//! neither side has to agree on positions with the other.
use crate::Field;
use std::ops::Range;

/// What the editor sends. The text can be a password, so it has no Debug form.
#[derive(Clone, PartialEq, Eq)]
pub struct Sent {
    pub field: Field,
    pub revision: u64,
    pub serial: u64,
    pub text: String,
}

/// What the engine answers after each turn that involved the field.
#[derive(Clone, PartialEq, Eq)]
pub struct Published {
    pub text: String,
    /// The last edit the app took.
    pub applied: u64,
    /// How many times the app has written the field itself.
    pub serial: u64,
}

/// A change measured from the end, where it still applies after the text
/// before it is replaced. All lengths are UTF-16 units.
#[derive(Clone)]
struct Splice {
    revision: u64,
    suffix: usize,
    removed: usize,
    inserted: String,
}

/// The editor's record of the changes the app has not taken yet.
pub struct Draft {
    field: Field,
    text: Vec<u16>,
    revision: u64,
    serial: u64,
    waiting: Vec<Splice>,
    /// The edit that Enter sent, until the app has taken it.
    submitted: Option<u64>,
}

/// The app's text, with the person's later changes made again on top of it.
#[derive(PartialEq, Eq)]
pub struct Written {
    pub text: String,
    /// The caret's place after the last repeated change, or the end.
    pub caret: usize,
    /// Set when a change was repeated. Send it as the newest edit.
    pub sent: Option<Sent>,
    /// The app wrote the field before it saw the text that Enter sent. Submit
    /// again after `sent`.
    pub submit: bool,
}

impl Draft {
    pub fn new(field: Field, published: &Published) -> Self {
        Self {
            field,
            text: published.text.encode_utf16().collect(),
            revision: published.applied,
            serial: published.serial,
            waiting: Vec::new(),
            submitted: None,
        }
    }

    pub fn field(&self) -> Field {
        self.field
    }

    /// Send the text. The answer is the edit that the app must have taken first.
    pub fn submit(&mut self) -> u64 {
        self.submitted = Some(self.revision);
        self.revision
    }

    /// The last app write this draft has taken.
    pub fn serial(&self) -> u64 {
        self.serial
    }

    pub fn text(&self) -> String {
        String::from_utf16_lossy(&self.text)
    }

    /// Record one change of the text the editor shows, in UTF-16 units.
    pub fn edit(&mut self, replaced: Range<usize>, inserted: &str) -> Sent {
        self.revision += 1;
        self.waiting.push(Splice {
            revision: self.revision,
            suffix: self.text.len() - replaced.end,
            removed: replaced.len(),
            inserted: inserted.into(),
        });
        self.text.splice(replaced, inserted.encode_utf16());
        self.sent()
    }

    fn sent(&self) -> Sent {
        Sent {
            field: self.field,
            revision: self.revision,
            serial: self.serial,
            text: self.text(),
        }
    }

    /// Take the engine's answer. Some means the app wrote the field.
    ///
    /// Hold the newest answer during a composition and give it when that ends.
    pub fn receive(&mut self, published: &Published, limit: usize) -> Option<Written> {
        self.waiting.retain(|s| s.revision > published.applied);
        self.submitted = self.submitted.filter(|&at| at > published.applied);
        if published.serial <= self.serial {
            return None;
        }
        self.serial = published.serial;
        let text = &mut self.text;
        text.clear();
        text.extend(published.text.encode_utf16());
        let limit = limit.max(text.len());
        let mut caret = text.len();
        // Text typed after Enter belongs to the next submit.
        let submit = self.submitted.take() == Some(self.revision);
        self.revision += u64::from(!self.waiting.is_empty());
        self.submitted = submit.then_some(self.revision);
        for splice in &mut self.waiting {
            let end = boundary(text, text.len().saturating_sub(splice.suffix));
            let start = boundary(text, end.saturating_sub(splice.removed));
            let units = splice.inserted.encode_utf16().count();
            if text.len() - (end - start) + units > limit {
                splice.inserted.clear();
            }
            splice.suffix = text.len() - end;
            splice.removed = end - start;
            splice.revision = self.revision;
            text.splice(start..end, splice.inserted.encode_utf16());
            caret = text.len() - splice.suffix;
        }
        Some(Written {
            text: self.text(),
            caret,
            sent: (!self.waiting.is_empty()).then(|| self.sent()),
            submit,
        })
    }
}

/// Step back from the middle of a surrogate pair.
fn boundary(text: &[u16], at: usize) -> usize {
    at - usize::from(matches!(text.get(at), Some(0xdc00..=0xdfff)))
}

/// The engine's record of one field: who wrote the value it shows.
pub struct Ledger {
    applied: u64,
    serial: u64,
    /// What the field shows. The app may never store what a person types.
    text: String,
    /// The value the app last gave, if its page binds or states one.
    given: Option<String>,
}

impl Ledger {
    pub fn new(given: Option<&str>) -> Self {
        Self {
            applied: 0,
            serial: 0,
            text: given.unwrap_or_default().into(),
            given: given.map(str::to_owned),
        }
    }

    pub fn applied(&self) -> u64 {
        self.applied
    }

    /// Whether the app may take this edit. One made before the author saw the
    /// app's last write waits for the editor to make it again on the new text.
    pub fn fresh(&self, sent: &Sent) -> bool {
        sent.serial == self.serial && sent.revision > self.applied
    }

    pub fn take(&mut self, sent: &Sent) -> bool {
        let current = self.fresh(sent);
        if current {
            self.applied = sent.revision;
            self.text.clone_from(&sent.text);
        }
        current
    }

    /// Compare what the app gives now. A value that stays the same is not a
    /// write, so an app that ignores its input does not undo the typing.
    pub fn observe(&mut self, given: Option<&str>) {
        if self.given.as_deref() == given {
            return;
        }
        self.given = given.map(str::to_owned);
        if let Some(text) = given.filter(|text| *text != self.text) {
            self.text = text.into();
            self.serial += 1;
        }
    }

    /// Take text that came from outside the editor, which then shows it.
    pub fn replace(&mut self, text: &str) {
        self.text = text.into();
        self.serial += 1;
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn publish(&self) -> Published {
        Published {
            text: self.text.clone(),
            applied: self.applied,
            serial: self.serial,
        }
    }
}
