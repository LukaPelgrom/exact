//! The runs of one paragraph, shared by measurement and painting (LLP 1271.007 D1).
use super::*;
use display::font::ParagraphFacts;
use exact_scene::{text::ResolvedStyle, Text};
use windows::core::Interface;

/// What changes a run's glyphs or the lines drawn with them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Face {
    pub size: f32,
    pub weight: u16,
    pub italic: bool,
    pub family: u16,
    pub spacing: f32,
    pub tabular: bool,
    /// Underline is bit 0 and strikethrough is bit 1.
    pub decoration: u8,
}

/// One run's range in UTF-16 units, after white space has collapsed.
#[derive(Clone, Copy, Debug)]
pub struct Span {
    pub range: DWRITE_TEXT_RANGE,
    pub face: Face,
    pub ink: Option<u32>,
}

#[derive(Default)]
pub struct Runs {
    pub chars: Vec<u16>,
    pub spans: Vec<Span>,
}

impl Face {
    /// The generic families in the plan's order (LLP 1019 D1).
    pub fn family(&self) -> windows::core::PCWSTR {
        match self.family {
            3 | 4 => w!("Georgia"),
            5 | 6 => w!("Consolas"),
            _ => w!("Segoe UI"),
        }
    }

    pub fn slant(&self) -> DWRITE_FONT_STYLE {
        if self.italic {
            DWRITE_FONT_STYLE_ITALIC
        } else {
            DWRITE_FONT_STYLE_NORMAL
        }
    }

    pub fn of(view: &View<'_>, node: u32) -> Self {
        let meta = view.companion.node(node);
        let facts = meta.and_then(|m| m.paragraph).unwrap_or_default();
        let tag = meta.and_then(|m| m.semantic_tag.as_deref());
        let weight = match facts.weight {
            0 if tag == Some("strong") => 700,
            0 => 400,
            weight => weight,
        };
        Self {
            size: if facts.size > 0. { facts.size } else { 16. },
            weight,
            italic: tag == Some("em") || meta.is_some_and(|m| m.font_slant != 0),
            family: facts.family,
            spacing: facts.spacing,
            tabular: facts.numeric != 0,
            decoration: meta.map_or(0, |m| m.text_decoration_line),
        }
    }

    pub fn styled(style: &ResolvedStyle) -> Self {
        Self {
            size: style.font_size,
            weight: style.font_weight,
            italic: style.font_style as u8 != 0,
            family: style.font_family,
            spacing: style.letter_spacing,
            tabular: style.font_variant_numeric != 0,
            decoration: 0,
        }
    }

    /// Set what `base` does not already give the whole layout.
    unsafe fn apply(
        &self,
        factory: &IDWriteFactory,
        layout: &IDWriteTextLayout,
        base: &Face,
        range: DWRITE_TEXT_RANGE,
    ) -> Result<()> {
        if self.size != base.size {
            layout.SetFontSize(self.size.max(0.01), range)?;
        }
        if self.weight != base.weight {
            layout.SetFontWeight(DWRITE_FONT_WEIGHT(self.weight.into()), range)?;
        }
        if self.italic != base.italic {
            layout.SetFontStyle(self.slant(), range)?;
        }
        if self.family != base.family {
            layout.SetFontFamilyName(self.family(), range)?;
        }
        if self.spacing != 0. {
            layout.cast::<IDWriteTextLayout1>()?.SetCharacterSpacing(
                0.,
                self.spacing,
                0.,
                range,
            )?;
        }
        if self.tabular {
            let figures = factory.CreateTypography()?;
            figures.AddFontFeature(DWRITE_FONT_FEATURE {
                nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
                parameter: 1,
            })?;
            layout.SetTypography(&figures, range)?;
        }
        if self.decoration & 1 != 0 {
            layout.SetUnderline(true, range)?;
        }
        if self.decoration & 2 != 0 {
            layout.SetStrikethrough(true, range)?;
        }
        Ok(())
    }
}

impl Runs {
    /// Append text and collapse white space across the boundary between runs.
    pub fn push(&mut self, text: &str, space: WhiteSpace, face: Face, ink: Option<u32>) {
        let start = self.chars.len() as u32;
        if space.preserves() {
            self.chars.extend(text.encode_utf16());
        } else {
            for ch in text.chars() {
                let line = ch == '\n' && space == WhiteSpace::PreLine;
                if line {
                    self.trim();
                    self.chars.push(10);
                } else if !ch.is_ascii_whitespace() {
                    self.chars.extend(ch.encode_utf16(&mut [0; 2]).iter());
                } else if !matches!(self.chars.last(), None | Some(32 | 10)) {
                    self.chars.push(32);
                }
            }
        }
        let start = start.min(self.chars.len() as u32);
        self.spans.push(Span {
            range: DWRITE_TEXT_RANGE {
                startPosition: start,
                length: self.chars.len() as u32 - start,
            },
            face,
            ink,
        });
    }

    fn trim(&mut self) {
        if self.chars.last() == Some(&32) {
            self.chars.pop();
            let end = self.chars.len() as u32;
            for span in &mut self.spans {
                span.range.startPosition = span.range.startPosition.min(end);
                span.range.length = span.range.length.min(end - span.range.startPosition);
            }
        }
    }

    pub fn finish(mut self, space: WhiteSpace) -> Self {
        if !space.preserves() {
            self.trim();
        }
        self
    }

    pub fn measured(request: &Measurement<'_>) -> Self {
        let space = request.paragraph.white_space;
        let mut runs = Self::default();
        for run in request.runs {
            runs.push(&run.text, space, Face::styled(&run.style), None);
        }
        runs.finish(space)
    }

    /// A paragraph's nested texts in reading order with the ink of each.
    pub fn nested(view: &View<'_>, node: u32, palette: Palette) -> Self {
        let (space, _) = ParagraphFacts::wrapping(view.companion.node(node));
        let mut runs = Self::default();
        let mut stack = vec![(node, palette, 0, None)];
        while let Some((id, palette, line, ink)) = stack.pop() {
            let Some(item) = view.snapshot.item(id) else {
                continue;
            };
            let palette = palette.enter(view.companion, id);
            let ink = palette.text_ink(view.snapshot, id).or(ink);
            let mut face = Face::of(view, id);
            face.decoration |= line;
            if let Some((_, text)) = view.snapshot.row::<Text>(id) {
                runs.push(text, space, face, ink);
            }
            let children = item.children.iter().rev();
            stack.extend(children.map(|&id| (id, palette, face.decoration, ink)));
        }
        runs.finish(space)
    }

    pub fn apply(
        &self,
        factory: &IDWriteFactory,
        layout: &IDWriteTextLayout,
        base: &Face,
    ) -> Result<()> {
        for span in self.spans.iter().filter(|s| s.range.length != 0) {
            unsafe { span.face.apply(factory, layout, base, span.range)? };
        }
        Ok(())
    }
}

/// Narrow a short paragraph while it keeps the same number of lines.
pub fn balance(layout: &IDWriteTextLayout) -> Result<()> {
    let lines = || unsafe {
        let mut metrics = DWRITE_TEXT_METRICS::default();
        layout.GetMetrics(&mut metrics)?;
        Ok::<_, windows::core::Error>(metrics.lineCount)
    };
    let count = lines()?;
    if !(2..=6).contains(&count) {
        return Ok(());
    }
    let (mut low, mut high) = (1, unsafe { layout.GetMaxWidth() }.ceil() as i32);
    while low < high {
        let middle = low + (high - low) / 2;
        unsafe { layout.SetMaxWidth(middle as f32)? };
        if lines()? > count {
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    unsafe { layout.SetMaxWidth(high as f32) }
}

/// Keep the first lines and end the last of them with an ellipsis.
pub fn clamp(factory: &IDWriteFactory, layout: &IDWriteTextLayout, most: u32) -> Result<f32> {
    unsafe {
        let mut metrics = DWRITE_TEXT_METRICS::default();
        layout.GetMetrics(&mut metrics)?;
        if metrics.lineCount <= most {
            return Ok(metrics.height);
        }
        let mut lines = vec![DWRITE_LINE_METRICS::default(); metrics.lineCount as usize];
        layout.GetLineMetrics(Some(&mut lines), &mut metrics.lineCount)?;
        let height = lines[..most as usize].iter().map(|l| l.height).sum::<f32>();
        // Half a unit admits the last line despite rounding and is less than any line.
        layout.SetMaxHeight(height + 0.5)?;
        ellipsis(factory, layout)?;
        Ok(height)
    }
}

pub fn ellipsis(factory: &IDWriteFactory, layout: &IDWriteTextLayout) -> Result<()> {
    unsafe {
        let sign = factory.CreateEllipsisTrimmingSign(layout)?;
        let trim = DWRITE_TRIMMING {
            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
            ..Default::default()
        };
        layout.SetTrimming(&trim, &sign)
    }
}
