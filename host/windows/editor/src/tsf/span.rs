//! Text clients keep offsets in the live document, without retaining its contents.
use super::*;

pub type Span = Rc<TrackedSpan>;

pub struct TrackedSpan {
    ends: Cell<[usize; 2]>,
    document: bool,
}

impl TrackedSpan {
    pub fn range(&self) -> Range<usize> {
        let [start, end] = self.ends.get();
        start..end
    }

    pub fn is_document(&self) -> bool {
        self.document
    }

    fn edit(&self, old: &Range<usize>, next: usize) {
        let [start, end] = self.ends.get();
        let shift = |p: usize| p.saturating_sub(old.end) + next;
        // An insertion on either outside edge stays outside the range.
        // A collapsed insertion point follows the inserted text.
        if self.document {
            self.ends.set([0, shift(end)]);
        } else if start >= old.end || (start == end && old.contains(&start)) {
            self.ends.set([shift(start), shift(end)]);
        } else if end > old.start {
            self.ends.set([start.min(old.start), shift(end)]);
        }
    }
}

#[derive(Clone, Copy)]
pub enum SpanUnit {
    Character,
    Word,
    Line,
    Paragraph,
    Document,
}

impl Document {
    // Count hard breaks up to the first paragraph with measured wraps
    // in the direction of travel. Never skip that paragraph.
    fn paragraph_steps(
        &self,
        line: usize,
        forward: bool,
        steps: usize,
        painted: Option<Range<usize>>,
    ) -> (usize, usize) {
        let from = line + usize::from(!forward);
        let target = if steps == 1 {
            line + usize::from(forward)
        } else if forward {
            // A final newline and the document end share one stop.
            let end = self.text.char_to_line(self.text.len_chars() - 1) + 1;
            let limit = painted.filter(|p| from < p.start).map_or(end, |p| p.start);
            (from + steps).min(limit)
        } else {
            let limit = painted.filter(|p| from > p.end).map_or(0, |p| p.end);
            from.saturating_sub(steps).max(limit)
        };
        let dest = self.text.line_to_char(target);
        (self.text.char_to_utf16_cu(dest), from.abs_diff(target))
    }
}

impl Store {
    pub(super) fn record_edit(&self, edit: Edit, next: usize) -> TS_TEXTCHANGE {
        let change = text_change(&edit.replaced, next);
        self.spans.borrow_mut().retain(|weak| {
            let Some(span) = weak.upgrade() else {
                return false;
            };
            span.edit(&edit.replaced, next);
            true
        });
        self.edits.borrow_mut().push(edit);
        change
    }

    /// The document range includes future insertions at both edges.
    pub fn track(&self, range: Option<Range<usize>>) -> Result<Span> {
        let doc = self.document.try_borrow().map_err(|_| TS_E_SYNCHRONOUS)?;
        let document = range.is_none();
        let range = range.unwrap_or(0..doc.units());
        doc.chars(&range).map_err(position)?;
        let span = Rc::new(TrackedSpan {
            ends: Cell::new([range.start, range.end]),
            document,
        });
        let mut spans = self.spans.borrow_mut();
        if spans.len() == spans.capacity() {
            spans.retain(|s| s.strong_count() != 0);
        }
        spans.push(Rc::downgrade(&span));
        Ok(span)
    }

    #[cfg(feature = "markdown")]
    pub fn markdown(&self) -> Result<Option<crate::Markdown>> {
        let doc = self.document.try_borrow().map_err(|_| TS_E_SYNCHRONOUS)?;
        Ok(doc.markdown())
    }

    pub fn span_text(&self, range: Range<usize>, max: i32) -> Result<Vec<u16>> {
        require(max >= -1)?;
        let doc = self.document.try_borrow().map_err(|_| TS_E_SYNCHRONOUS)?;
        let chars = doc.chars(&range).map_err(position)?;
        let end = doc
            .text
            .utf16_cu_to_char(range.start + range.len().min(max as usize));
        Ok(super::utf16(doc.text.slice(chars.start..end), |unit| unit))
    }

    /// Search UTF-16 blocks in order. The callback returns the offset of
    /// the first match in that direction, relative to the block.
    pub fn span_find(
        &self,
        mut at: Range<usize>,
        width: usize,
        backward: bool,
        mut find: impl FnMut(&[u16]) -> Option<usize>,
    ) -> Result<Option<Range<usize>>> {
        require(width != 0)?;
        let doc = self.document.try_borrow().map_err(|_| TS_E_SYNCHRONOUS)?;
        doc.chars(&at).map_err(position)?;
        if width > at.len() {
            return Ok(None);
        }
        // Overlap by width - 1 so each possible start belongs to one block.
        // For long terms, advance at least as far as the overlap.
        let capacity = at.len().min(4096.max(width) + width - 1);
        let mut block = vec![0; capacity];
        while at.len() >= width {
            let n = at.len().min(capacity);
            let base = if backward { at.end - n } else { at.start };
            doc.read(base..base + n, &mut block[..n])
                .map_err(position)?;
            if let Some(i) = find(&block[..n]) {
                require(i <= n - width)?;
                return Ok(Some(base + i..base + i + width));
            }
            let step = n - width + 1;
            if backward {
                at.end -= step;
            } else {
                at.start += step;
            }
        }
        Ok(None)
    }

    pub fn caret_offset(&self) -> usize {
        self.anchor_and_caret(&self.selection()).1
    }

    pub fn select_span(&self, range: Range<usize>) -> Result<()> {
        let revision = self.document.borrow().revision();
        self.begin_host_action()?;
        if self.is_composing() || self.document.borrow().revision() != revision {
            return Err(TS_E_SYNCHRONOUS.into());
        }
        self.service_write(|| {
            let moved = self.selection() != range;
            self.set_selection(range, caret())?;
            self.notify(None, moved)
        })
    }

    pub fn reveal_span(&self, range: Range<usize>, top: bool) -> Result<()> {
        let doc = self.document.try_borrow().map_err(|_| TS_E_SYNCHRONOUS)?;
        doc.chars(&range).map_err(position)?;
        let at = if top || range.is_empty() {
            range.start
        } else {
            doc.adjacent(range.end, false).map_err(position)?
        };
        self.reveal.set(Reveal::Text(at, top));
        Ok(())
    }

    /// Return the UTF-16 position and the signed number of graphemes moved.
    /// Set expand when the destination must still contain a character.
    pub fn span_characters(&self, at: usize, count: i32, expand: bool) -> Result<(usize, i32)> {
        self.document
            .try_borrow()
            .map_err(|_| TS_E_SYNCHRONOUS)?
            .characters(at, count, expand)
            .map_err(position)
    }

    pub fn span_paragraphs(&self, at: usize, count: i32, expand: bool) -> Result<(usize, i32)> {
        self.span_move(at, SpanUnit::Paragraph, count, expand)
    }

    pub fn span_lines(&self, at: usize, count: i32, expand: bool) -> Result<(usize, i32)> {
        self.span_move(at, SpanUnit::Line, count, expand)
    }

    /// Count only the units reached. A nonempty range needs one
    /// unit left at its destination for the caller to select.
    pub fn span_move(
        &self,
        mut at: usize,
        unit: SpanUnit,
        count: i32,
        expand: bool,
    ) -> Result<(usize, i32)> {
        match unit {
            SpanUnit::Character => return self.span_characters(at, count, expand),
            SpanUnit::Word => return self.span_words(at, count, expand),
            SpanUnit::Line | SpanUnit::Paragraph | SpanUnit::Document => {}
        }
        let doc = self.document.try_borrow().map_err(|_| TS_E_SYNCHRONOUS)?;
        let mut ch = doc.chars(&(at..at)).map_err(position)?.start;
        let forward = count > 0;
        let edge = if forward { doc.units() } else { 0 };
        if count == 0 || at == edge {
            return Ok((at, 0));
        }
        let view = match unit {
            SpanUnit::Document if expand && forward => return Ok((at, 0)),
            SpanUnit::Document => return Ok((edge, count.signum())),
            SpanUnit::Line => self.painted_layout(),
            _ => None,
        };
        let mut moved = 0;
        loop {
            let line = doc.text.char_to_line(if forward { ch } else { ch - 1 });
            let left = count.abs_diff(moved) as usize;
            let rows = match &view {
                Some(layout) => layout.line_steps(line, at, forward, left)?,
                None => None,
            };
            let (next, steps) = rows.unwrap_or_else(|| {
                let painted = view.as_ref().map(|v| v.paragraph_range());
                doc.paragraph_steps(line, forward, left, painted)
            });
            if expand && forward && next == edge {
                // A nonempty range must still cover a line after moving.
                if steps > 1 {
                    at = self.span_step(edge, unit, false)?;
                    moved += steps as i32 - 1;
                }
                break;
            }
            at = next;
            moved += count.signum() * steps as i32;
            if moved == count || at == edge {
                break;
            }
            ch = doc.text.utf16_cu_to_char(at);
        }
        Ok((at, moved))
    }

    pub fn span_step(&self, at: usize, unit: SpanUnit, forward: bool) -> Result<usize> {
        let count = if forward { 1 } else { -1 };
        self.span_move(at, unit, count, false).map(|(next, _)| next)
    }

    pub fn span_at(&self, point: POINT) -> Result<usize> {
        self.with_layout(|l| Ok(l.hit(point, GXFPF_NEAREST | GXFPF_ROUND_NEAREST)?.at))
    }

    pub fn visible_spans(&self) -> Result<Vec<Range<usize>>> {
        let Some(view) = self.painted_layout().filter(|_| self.visible()) else {
            let at = self.caret_offset();
            return Ok(std::iter::once(at..at).collect());
        };
        view.visible_spans()
    }

    pub fn span_rects(&self, range: Range<usize>) -> Result<Vec<RECT>> {
        if range.is_empty() || !self.visible() {
            return Ok(Vec::new());
        }
        self.painted_layout()
            .map_or_else(|| Ok(Vec::new()), |view| view.span_rects(range))
    }
}
