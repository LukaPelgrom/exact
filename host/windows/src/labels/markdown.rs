//! DirectWrite ranges over the displayed Markdown text (LLP 1186.005 D1).
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use exact_scene::MarkdownRun as Span;
use windows::Win32::Foundation::E_INVALIDARG;

struct Face {
    size: f32,
    weight: u32,
    italic: bool,
    mono: bool,
    strike: bool,
}

impl Face {
    fn apply(
        &self,
        layout: &IDWriteTextLayout,
        base: Style,
        range: DWRITE_TEXT_RANGE,
    ) -> Result<()> {
        unsafe {
            if self.size != base.size {
                layout.SetFontSize(self.size, range)?;
            }
            if self.weight != u32::from(base.weight) {
                layout.SetFontWeight(DWRITE_FONT_WEIGHT(self.weight as i32), range)?;
            }
            if self.italic != base.italic {
                let style = if self.italic {
                    DWRITE_FONT_STYLE_ITALIC
                } else {
                    DWRITE_FONT_STYLE_NORMAL
                };
                layout.SetFontStyle(style, range)?;
            }
            if self.mono {
                layout.SetFontFamilyName(w!("Consolas"), range)?;
            }
            if self.strike {
                layout.SetStrikethrough(true, range)?;
            }
        }
        Ok(())
    }
}

pub(super) fn measure(
    layout: &IDWriteTextLayout,
    base: Style,
    request: &Measurement<'_>,
) -> Result<()> {
    let mut start = 0u32;
    for run in request.runs {
        let style = run.style;
        let face = Face {
            size: style.font_size,
            weight: style.font_weight.into(),
            italic: style.font_style as u8 != 0,
            mono: style.font_family == 6,
            strike: false,
        };
        let length = u32::try_from(run.text.encode_utf16().count()).map_err(|_| E_INVALIDARG)?;
        let range = DWRITE_TEXT_RANGE {
            startPosition: start,
            length,
        };
        start = start.checked_add(length).ok_or(E_INVALIDARG)?;
        if length != 0 {
            face.apply(layout, base, range)?;
        }
    }
    Ok(())
}

pub(super) fn paint(layout: &IDWriteTextLayout, base: Style, text: &str, wire: &str) -> Result<()> {
    let bytes = STANDARD.decode(wire).map_err(|_| E_INVALIDARG)?;
    let records = bytes.chunks_exact(Span::LAYOUT_SIZE);
    if !records.remainder().is_empty() {
        return Err(E_INVALIDARG.into());
    }
    let mut chars = text.chars();
    let mut start = 0u32;
    for record in records {
        let read =
            |offset: usize| u32::from_le_bytes(record[offset..offset + 4].try_into().unwrap());
        let length = read(Span::OFFSET_LENGTH);
        let range = DWRITE_TEXT_RANGE {
            startPosition: start,
            length,
        };
        let end = start.checked_add(length).ok_or(E_INVALIDARG)?;
        while start < end {
            start = start
                .checked_add(chars.next().ok_or(E_INVALIDARG)?.len_utf16() as u32)
                .ok_or(E_INVALIDARG)?;
        }
        if length == 0 || start != end {
            return Err(E_INVALIDARG.into());
        }
        Face {
            size: f32::from_bits(read(Span::OFFSET_SIZE)),
            weight: read(Span::OFFSET_WEIGHT),
            italic: read(Span::OFFSET_SLANT) != 0,
            mono: read(Span::OFFSET_FAMILY) == 6,
            strike: read(Span::OFFSET_DECORATION) & 2 != 0,
        }
        .apply(layout, base, range)?;
    }
    if chars.next().is_some() {
        return Err(E_INVALIDARG.into());
    }
    Ok(())
}
