use super::{
    named, range, tokens, BodyFont, ComputedStyle, CoreFault, Display, InlineStyle, MalformedStyle,
    SelectorState, StyleOperand, StylePropId, StyleSite, StyleValue, TokenWork, GRID_REM,
    INHERITS_COLOR, INHERITS_INSET_VISIBILITY, INSETS_READ,
};
use alloc::vec::Vec;

/// A session's border widths use the same device grid for layout and paint.
/// Only a host that selects the grid links the width calculation.
#[derive(Clone, Copy, Debug)]
pub struct BorderGrid {
    scale: f32,
    resolve: fn(f32, StyleValue) -> StyleValue,
}

impl BorderGrid {
    pub fn new(scale: f32) -> Option<Self> {
        fn resolve(scale: f32, value: StyleValue) -> StyleValue {
            let width = match value {
                StyleValue::Hairline => 1. / scale,
                StyleValue::Factor(bits) => {
                    let width = f32::from_bits(bits);
                    let pixels = width * scale;
                    // Match the kernel's tolerance near integral widths. Positive
                    // f32 values from 2^23 on already have no fractional bits.
                    if pixels == 0. || pixels >= 8_388_608. {
                        return value;
                    }
                    ((pixels + 0.001) as u32).max(1) as f32 / scale
                }
                _ => return value,
            };
            StyleValue::Factor(width.to_bits())
        }
        (scale.is_finite() && scale >= 1.).then_some(Self { scale, resolve })
    }
}

impl StyleSite {
    pub(crate) fn compute(
        &self,
        state: &SelectorState,
        inline: &InlineStyle,
        parent: Option<&ComputedStyle>,
        column: named::FontColumn,
        kind: crate::layout_seam::LayoutKind,
        body: BodyFont,
        work: &TokenWork,
        environment: Option<&crate::layout_seam::insets::Insets>,
        borders: Option<BorderGrid>,
    ) -> Result<ComputedStyle, CoreFault> {
        let safe_area = environment.map(|e| e.values);
        let mut style = ComputedStyle::default();
        style.font_size = body.size.units;
        style.text.precise_size = body.size.precise;
        if let Some(p) = parent {
            style.text = p.text;
            style.text.presence &= !8;
            style.direction = p.direction;
            style.font_size = p.font_size;
        }
        let rules = self.0.as_ref().map_or(&[][..], |ir| ir.rules.as_slice());
        let metadata = kind == crate::layout_seam::LayoutKind::Metadata;
        let mut declared = 0u128;
        let mut implied = 0u64;
        if rules.is_empty() && inline.is_empty() {
            if let Some(p) = parent.filter(|p| p.has_custom_tokens()) {
                style.tokens = tokens::resolve_tokens(Vec::new(), Some(p), work)?;
            }
            if safe_area.is_some() {
                if !metadata {
                    style.inherits |= INHERITS_INSET_VISIBILITY;
                }
                style.inset_hidden = metadata || parent.is_some_and(|p| p.inset_hidden);
            }
        } else {
            const _: () = assert!((StylePropId::LAST.0 as usize) <= 128);
            let mut winners = [None; StylePropId::LAST.0 as usize];
            let mut custom = Vec::new();
            let cascade = rules
                .iter()
                .filter(|r| state.matches(r.selector))
                .map(|r| (r.property.0, r.operand))
                .chain(inline.as_slice().iter().copied());
            for (property, operand) in cascade {
                if property < 0x8000 {
                    let idx = usize::from(property) - 1;
                    winners[idx] = Some(operand);
                    declared |= 1u128 << idx;
                } else {
                    custom.try_reserve(1)?;
                    custom.push(tokens::declaration(
                        property & 0x7fff,
                        custom.len(),
                        operand,
                    ));
                }
            }
            if !custom.is_empty() || parent.is_some_and(ComputedStyle::has_custom_tokens) {
                style.tokens = tokens::resolve_tokens(custom, parent, work)?;
            }
            let resolve = |style: &ComputedStyle, op| match op {
                StyleOperand::Value(v) | StyleOperand::Implied(v) => Some(v),
                StyleOperand::Var { token, fallback } => style.token(token).or(fallback),
            };
            if safe_area.is_some() {
                let display = winners[usize::from(StylePropId::DISPLAY.0 - 1)]
                    .and_then(|op| resolve(&style, op));
                let hidden_here = metadata || display == Some(StyleValue::Display(Display::None));
                if !hidden_here {
                    style.inherits |= INHERITS_INSET_VISIBILITY;
                }
                style.inset_hidden = hidden_here || parent.is_some_and(|p| p.inset_hidden);
            }
            let mut named = None;
            let mut shorthand = false;
            let mut relative = 0u128;
            let mut insets_read = 0u16;
            let parent_font = parent.map_or(body.points(), |s| s.text.size(s.font_size));
            let mut mask = declared;
            while mask != 0 {
                let i = mask.trailing_zeros() as usize;
                mask &= mask - 1;
                let Some(op) = winners[i] else { continue };
                let prop = StylePropId(i as u16 + 1);
                let value = resolve(&style, op);
                if let Some(v) = value.filter(|&v| prop.accepts(v)) {
                    if i < 64 {
                        if matches!(op, StyleOperand::Implied(_)) {
                            implied |= 1 << i;
                        } else {
                            style.written |= 1 << i;
                        }
                    }
                    if let StyleValue::Em(_) = v {
                        // Keep resolved variables in the winner table until the font is final.
                        winners[i] = Some(StyleOperand::Value(v));
                        relative |= 1 << i;
                        continue;
                    }
                    let v = if let StyleValue::OverlayWidth(width) = v {
                        style.overlay_edges |=
                            1 << prop.border_width_side().ok_or(MalformedStyle)?;
                        StyleValue::Factor(width)
                    } else if let StyleValue::LengthRamp(id) = v {
                        style.named = true;
                        StyleValue::Points(column.length(id, body)?.to_bits())
                    } else if let StyleValue::Rem(bits) = v {
                        style.named = column.tracks_body();
                        let resolved = range::em_length(body.points(), f32::from_bits(bits))?;
                        StyleValue::Points(resolved.to_bits())
                    } else if let StyleValue::Inset(inset) = v {
                        if style.inset_hidden {
                            continue;
                        }
                        let sample = safe_area.ok_or(MalformedStyle)?;
                        insets_read |= 1 << inset.edge;
                        // Preserve the winning padding's source after resolving its length.
                        // The low byte remains the subscription mask.
                        if prop.padding_side() == Some(usize::from(inset.edge)) {
                            insets_read |= 1 << (8 + inset.edge);
                        }
                        let units = sample[usize::from(inset.edge)]
                            .checked_add(inset.adjustment)
                            .ok_or(CoreFault::IntegerOverflow)?;
                        StyleValue::Length(if prop.signed_inset() {
                            units
                        } else {
                            units.max(0)
                        })
                    } else {
                        v
                    };
                    match (prop, v) {
                        (StylePropId::FONT_SIZE, _) if let Some(font) = v.named_font() => {
                            named = Some(font)
                        }
                        _ if prop.font_math()
                            && let Some(input) = v.math_input() =>
                        {
                            use crate::layout_seam::insets::{FONT_ROOT, FONT_VIEWPORT};
                            let font = environment
                                .and_then(|e| e.font(input, body.points(), parent_font))
                                .ok_or(MalformedStyle)?;
                            if prop == StylePropId::LINE_HEIGHT {
                                style.apply(
                                    prop,
                                    StyleValue::Points(font.points.to_bits()),
                                    parent_font,
                                )?;
                            } else {
                                style.set_font_points(font.points)?;
                                if !font.reads_parent {
                                    style.inherits &= !2;
                                }
                            }
                            if font.reads_root {
                                insets_read |= u16::from(FONT_ROOT);
                            }
                            if font.reads_viewport {
                                insets_read |= u16::from(FONT_VIEWPORT);
                            }
                        }
                        (StylePropId::FONT_SIZE, StyleValue::Factor(bits)) => {
                            style.set_font_points(parent_font * f32::from_bits(bits))?;
                        }
                        (StylePropId::FONT_SIZE, StyleValue::Points(bits)) => {
                            style.set_font_points(f32::from_bits(bits))?;
                            style.inherits &= !2;
                        }
                        (StylePropId::SHORTHAND, StyleValue::Keyword(on)) => shorthand = on == 1,
                        (p, value)
                            if let Some(grid) = borders
                                && p.border_width_side().is_some() =>
                        {
                            style.apply(p, (grid.resolve)(grid.scale, value), parent_font)?;
                        }
                        (StylePropId::WEIGHT, StyleValue::HeadingWeight) => {
                            if column.heading() != 0 {
                                style.apply(prop, StyleValue::Keyword(column.heading()), 0.)?;
                            }
                        }
                        _ => style.apply(prop, v, parent_font)?,
                    }
                }
            }
            if let Some(font) = named {
                let own_leading =
                    (style.written | implied) & (1 << (StylePropId::LINE_HEIGHT.0 - 1)) != 0;
                column.start(&mut style, font, shorthand, own_leading, body)?;
                style.named = true;
            }
            while relative != 0 {
                let i = relative.trailing_zeros() as usize;
                relative &= relative - 1;
                let Some(StyleOperand::Value(StyleValue::Em(bits))) = winners[i] else {
                    unreachable!()
                };
                let size = style.text.size(style.font_size);
                let resolved = range::em_length(size, f32::from_bits(bits))?;
                style.apply(
                    StylePropId(i as u16 + 1),
                    StyleValue::Points(resolved.to_bits()),
                    0.,
                )?;
            }
            if insets_read != 0 {
                style.set_extension(INSETS_READ, StyleValue::Keyword(insets_read))?;
            }
            if style.grid_columns().is_some() {
                style.named |= column.tracks_body();
                style.set_extension(GRID_REM, StyleValue::Points(body.points().to_bits()))?;
            }
        }
        if metadata {
            style.display = Display::None;
        }
        // A link without href gets the browser's button default. A sheet
        // that resolves to unset still declares alignment and blocks it.
        const ALIGN: u64 = 1 << (StylePropId::TEXT_ALIGN.0 - 1);
        if kind == crate::layout_seam::LayoutKind::ButtonBox && declared & u128::from(ALIGN) == 0 {
            style.apply(StylePropId::TEXT_ALIGN, StyleValue::Keyword(2), 0.)?;
            implied |= ALIGN;
        }
        style.finish_typography(parent)?;
        if parent.and_then(ComputedStyle::interactive) == Some(false)
            && style.interactive().is_none()
        {
            style.set_extension(StylePropId::POINTER_EVENTS, StyleValue::Keyword(0))?;
        }
        style.text.author(
            implied,
            style.written,
            kind,
            style.appearance,
            &mut style.inherits,
        );
        if let Some(p) = parent.filter(|_| style.inherits & INHERITS_COLOR != 0) {
            style.color = p.color;
            style.dark = p.dark;
        }
        if super::ANDROID_IMAGE_SIZES && !kind.is_top_layer() {
            let definite = style
                .height
                .definite_image_height(style.position != 2)
                .unwrap_or_else(|| {
                    style.inherits |= super::INHERITS_IMAGE_HEIGHT;
                    parent.is_none_or(ComputedStyle::has_image_height)
                });
            if definite {
                style.inherits |= super::DEFINITE_IMAGE_HEIGHT;
            }
        }
        Ok(style)
    }
}

impl StyleValue {
    /// `None` means an in-flow percentage depends on its parent's height.
    pub fn definite_image_height(self, in_flow: bool) -> Option<bool> {
        match self {
            Self::Length(_) | Self::Points(_) => Some(true),
            Self::Percent(_) if in_flow => None,
            _ => Some(false),
        }
    }
}

impl ComputedStyle {
    pub(super) fn has_image_height(&self) -> bool {
        self.inherits & super::DEFINITE_IMAGE_HEIGHT != 0
    }
}

#[cfg(test)]
#[path = "compute_tests.rs"]
mod tests;

impl ComputedStyle {
    /// A single scrolling axis takes precedence over the layout of the children.
    pub fn horizontal_scroll(&self) -> bool {
        // Layout computes visible (0) opposite hidden (1) as auto (3).
        // Clip (4) leaves it visible. Scroll (2) is always explicit.
        match self.overflow {
            [2 | 3, 0 | 1 | 4] | [0, 1] => true,
            [1 | 4, 2 | 3] | [1, 0] => false,
            _ => self.display == Display::Flex && self.flex_direction == super::FlexDirection::Row,
        }
    }

    pub fn justify_items(&self) -> Option<u16> {
        match self.extension(StylePropId::JUSTIFY_ITEMS) {
            Some(StyleValue::Keyword(code)) => Some(code),
            _ => None,
        }
    }

    pub fn grid_columns(&self) -> Option<u32> {
        match self.extension(StylePropId::GRID_COLUMNS) {
            Some(StyleValue::GridColumns(id)) => Some(id),
            _ => None,
        }
    }

    pub fn grid_column(&self) -> Option<[u32; 2]> {
        match self.extension(StylePropId::GRID_COLUMN) {
            Some(StyleValue::GridPlacement(pair)) => Some(pair),
            _ => None,
        }
    }

    pub fn grid_row(&self) -> Option<[u32; 2]> {
        match self.extension(StylePropId::GRID_ROW) {
            Some(StyleValue::GridPlacement(pair)) => Some(pair),
            _ => None,
        }
    }

    pub fn grid_rem(&self) -> f32 {
        match self.extension(GRID_REM) {
            Some(StyleValue::Points(bits)) => f32::from_bits(bits),
            _ => 16.,
        }
    }
}
