//! A DirectWrite format and the settings it cannot carry.
use windows::Win32::Graphics::DirectWrite::*;
use windows_core::{Interface, Result};

/// What every paragraph of a field shares.
#[derive(Clone)]
pub(super) struct Format {
    pub text: IDWriteTextFormat,
    pub spacing: f32,
    pub tabular: bool,
}

impl Format {
    pub fn plain(text: IDWriteTextFormat) -> Self {
        Self {
            text,
            spacing: 0.,
            tabular: false,
        }
    }

    /// Set what a text format cannot carry.
    pub unsafe fn finish(
        &self,
        factory: &IDWriteFactory,
        layout: &IDWriteTextLayout,
        units: usize,
    ) -> Result<()> {
        let range = DWRITE_TEXT_RANGE {
            startPosition: 0,
            length: units as u32,
        };
        if self.spacing != 0. {
            let layout: IDWriteTextLayout1 = layout.cast()?;
            layout.SetCharacterSpacing(0., self.spacing, 0., range)?;
        }
        if self.tabular {
            let figures = factory.CreateTypography()?;
            figures.AddFontFeature(DWRITE_FONT_FEATURE {
                nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
                parameter: 1,
            })?;
            layout.SetTypography(&figures, range)?;
        }
        Ok(())
    }
}
