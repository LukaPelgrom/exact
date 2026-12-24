use super::{ComputedStyle, StylePropId, StyleValue};

impl StylePropId {
    pub const CONTROL_SIZE: Self = Self(88);
    pub const BUTTON_STYLE: Self = Self(89);
    pub const CONTROL_CORNER_STYLE: Self = Self(91);

    /// A bound edge can change the painted shape without moving the box.
    pub fn paints_edge(self) -> bool {
        self == Self::CONTROL_CORNER_STYLE
            || self.border_width_side().is_some()
            || self.border_style_side().is_some()
    }
}

impl ComputedStyle {
    /// Edge waivers, layout padding and the signed request for the native controller.
    pub fn safe_area_policy(&self) -> (u16, Option<[u16; 4]>, [i16; 4]) {
        use StyleValue::*;
        match self.extension(StylePropId::SAFE_AREA) {
            Some(Keyword(bits) | SafeAdjustment(bits, _)) => (bits, None, [0; 4]),
            Some(ControllerAdjustment(bits, edges)) => (bits, None, edges),
            Some(SafePadding(edges)) if edges != [0; 4] => (0, Some(edges), [0; 4]),
            _ => Default::default(),
        }
    }

    pub fn safe_area_reservation(&self) -> Option<[i32; 4]> {
        match self.extension(StylePropId::SAFE_AREA)? {
            StyleValue::SafePadding(edges) if edges != [0; 4] => Some(edges.map(i32::from)),
            StyleValue::SafeAdjustment(_, edges) if edges != [0; 4] => Some(edges.map(i32::from)),
            _ => None,
        }
    }

    fn control_keyword(&self, property: StylePropId) -> u32 {
        match self.extension(property) {
            Some(StyleValue::Keyword(value)) => u32::from(value),
            _ => 0,
        }
    }

    /// Platform style ordinal and control size. Zero leaves the configuration default alone.
    pub fn button_configuration(&self) -> [u32; 2] {
        [StylePropId::BUTTON_STYLE, StylePropId::CONTROL_SIZE].map(|p| self.control_keyword(p))
    }
    pub fn control_corner_style(&self) -> u32 {
        self.control_keyword(StylePropId::CONTROL_CORNER_STYLE)
    }
    pub fn interactive(&self) -> Option<bool> {
        match self.extension(StylePropId::POINTER_EVENTS) {
            Some(StyleValue::Keyword(on)) => Some(on != 0),
            _ => None,
        }
    }

    pub fn content_sized_field(&self) -> bool {
        cfg!(exact_native)
            && self.extension(StylePropId::FIELD_SIZING) == Some(StyleValue::Keyword(1))
    }
}
