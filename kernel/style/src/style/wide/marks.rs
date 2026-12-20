//! What holds a wide colour: each type that keeps `ColorValue`s visits
//! them into a [`WideMark`], for the sweep (`reclaim`). A type that comes to
//! hold a colour needs its visit here, or the sweep frees what it holds; a
//! stale read then says so (debug builds assert).

use super::WideMark;
use crate::generated::{StyleMask, COLOURED_MASK};
use crate::gradient::{BackgroundImage, Gradient};
use crate::style::symbols::SymbolPalette;
use crate::style::{BoxShadows, TextShadow};
use crate::style::{ColorValue, RowValue};
use crate::svg::filter::{FilterFn, FilterList};
use crate::svg::{Paint, PaintFallback};

/// Visit each colour held.
pub trait Colors {
    /// Mark each `ColorValue` this holds.
    fn colors(&self, m: &mut WideMark);
}

impl Colors for ColorValue {
    fn colors(&self, m: &mut WideMark) {
        m.color(*self);
    }
}

impl<T: Colors> Colors for Option<T> {
    fn colors(&self, m: &mut WideMark) {
        if let Some(c) = self {
            c.colors(m);
        }
    }
}

impl<T: Colors> Colors for [T] {
    fn colors(&self, m: &mut WideMark) {
        for c in self {
            c.colors(m);
        }
    }
}

impl Colors for Paint {
    fn colors(&self, m: &mut WideMark) {
        match self {
            Paint::Color(c) | Paint::Url(_, PaintFallback::Color(c)) => m.color(*c),
            _ => {}
        }
    }
}

impl Colors for BoxShadows {
    fn colors(&self, m: &mut WideMark) {
        for s in &self.0 {
            m.color(s.color);
        }
    }
}

impl Colors for TextShadow {
    fn colors(&self, m: &mut WideMark) {
        if let Some(s) = self.shadow() {
            s.color.colors(m);
        }
    }
}

impl Colors for Gradient {
    fn colors(&self, m: &mut WideMark) {
        for s in &self.stops {
            m.color(s.color);
        }
    }
}

impl Colors for BackgroundImage {
    fn colors(&self, m: &mut WideMark) {
        self.layers().colors(m);
    }
}

impl Colors for FilterList {
    fn colors(&self, m: &mut WideMark) {
        for f in &self.0 {
            if let FilterFn::DropShadow(.., Some(c)) = f {
                m.color(*c);
            }
        }
    }
}

impl Colors for SymbolPalette {
    fn colors(&self, m: &mut WideMark) {
        self.0.colors(m);
    }
}

impl Colors for RowValue<'_> {
    fn colors(&self, m: &mut WideMark) {
        match self {
            RowValue::ColorValue(c) => m.color(*c),
            RowValue::Paint(p) => p.colors(m),
            RowValue::BoxShadow(s) => s.colors(m),
            RowValue::TextShadow(s) => s.colors(m),
            RowValue::BackgroundImage(i) | RowValue::MaskImage(i) => i.colors(m),
            RowValue::Filter(f) => f.colors(m),
            RowValue::SymbolPalette(p) => p.colors(m),
            _ => {}
        }
    }
}

/// The rows whose values can hold a colour, as a mask: what a copy that
/// lays out and never paints (the Linux host's lookahead) clears.
pub fn coloured() -> StyleMask {
    COLOURED_MASK
}

/// Replace each wide colour held with its 8-bit colour, or 8-bit
/// `light-dark()` pair (its sRGB clip, what a painting host resolves it to
/// anyway): what a host keeps of paint it retains and paints as 8-bit
/// colours (an svg scene), so it holds no id and still flips scheme (LLP
/// 1121 stage 4). Mirrors [`Colors`]; after it, a visit marks nothing. A
/// gradient's ramp needs its stops' exact colours, so it keeps their
/// [`Values`](super::Values) instead.
pub trait Settle {
    /// Settle each wide `ColorValue` this holds.
    fn settle(&mut self);
}

impl Settle for ColorValue {
    fn settle(&mut self) {
        if let ColorValue::Wide(_) = self {
            *self = self.fallback();
        }
    }
}

impl<T: Settle> Settle for Option<T> {
    fn settle(&mut self) {
        if let Some(c) = self {
            c.settle();
        }
    }
}

impl<T: Settle> Settle for [T] {
    fn settle(&mut self) {
        for c in self {
            c.settle();
        }
    }
}

impl Settle for Paint {
    fn settle(&mut self) {
        match self {
            Paint::Color(c) | Paint::Url(_, PaintFallback::Color(c)) => c.settle(),
            _ => {}
        }
    }
}
