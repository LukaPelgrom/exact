//! What a platform's painter supplies: labels, focus marks and faces drawn elsewhere.
use super::{Palette, Quad, View};
#[cfg(feature = "dialogs")]
use crate::font;
#[cfg(feature = "native-fields")]
use crate::frame::inner;
use crate::frame::{Clip, Frame, Grid, Radii, Rect};
use exact_scene::text::WhiteSpace;
use exact_scene::Kind;

/// The backdrop under a glass box's tint and fill.
#[cfg(feature = "glass")]
#[derive(Clone, Copy)]
pub enum Glass {
    Canvas,
    Filter,
}

/// The current label in paint order. Button titles follow their background
/// and precede the focus indicator.
#[derive(Clone, Copy)]
pub struct Label<'a> {
    pub id: u32,
    pub text: &'a str,
    pub rect: Rect,
    /// Break lines at this width. Align and clip them to `rect`.
    pub width: u32,
    pub clip: Clip,
    pub ink: u32,
    pub button: bool,
    pub white_space: WhiteSpace,
    pub break_words: bool,
}

impl Label<'_> {
    pub fn field(&self, view: &View<'_>) -> bool {
        view.snapshot
            .item(self.id)
            .and_then(|item| Kind::of(item.node.kind))
            .is_some_and(|kind| {
                kind == Kind::Field || cfg!(feature = "toggles") && kind == Kind::Select
            })
    }
}

pub trait Native {
    /// Return `Some(Glass::Filter)` to soften the current CPU frame or
    /// `Some(Glass::Canvas)` when effects are off. `None` ignores the material.
    #[cfg(feature = "glass")]
    fn glass(&self) -> Option<Glass> {
        None
    }

    /// Mark focus on an authored face after its contents have reached the frame.
    fn focus(&self, frame: &mut Frame, rect: Rect, radii: Radii, clip: Clip, _palette: Palette) {
        frame.invert(rect, radii, clip);
        // Only the edge changes. A native editor takes its colour from the middle.
        #[cfg(feature = "native-fields")]
        {
            let (rect, radii) = inner(rect, radii, [4; 4]);
            frame.invert(rect, radii, clip);
        }
    }

    /// A scaled surface supplies all its own text. Controls and scroll
    /// ports keep their layout coordinates for input.
    fn grid(&self) -> Grid {
        Grid::ONE
    }

    /// A separate surface takes the whole face.
    fn delegate(&mut self, _id: u32, _kind: Kind, _rect: Rect) -> bool {
        false
    }

    fn delegate_scoped(&mut self, id: u32, kind: Kind, rect: Rect, _palette: Palette) -> bool {
        self.delegate(id, kind, rect)
    }

    /// A native painter owns every label or none. It may record a label
    /// at the current position in the batch until the first CPU draw.
    fn label(
        &mut self,
        _view: &View<'_>,
        _frame: &mut Frame,
        _label: Label<'_>,
        _batch: &mut Option<&mut Vec<Quad>>,
    ) -> bool {
        false
    }

    /// The height of a dialog's title in a column of this width.
    #[cfg(feature = "dialogs")]
    fn title_height(&mut self, _view: &View<'_>, _id: u32, _text: &str, _width: f32) -> f32 {
        font::LINE as f32
    }

    /// Draw a dialog's title. A painter with several weights sets it apart.
    #[cfg(feature = "dialogs")]
    fn title(
        &mut self,
        view: &View<'_>,
        frame: &mut Frame,
        label: Label<'_>,
        batch: &mut Option<&mut Vec<Quad>>,
    ) -> bool {
        self.label(view, frame, label, batch)
    }

    /// Draw a paragraph whose texts are its children, if this painter shapes them.
    fn paragraph(
        &mut self,
        _view: &View<'_>,
        _frame: &mut Frame,
        _label: Label<'_>,
        _palette: Palette,
        _batch: &mut Option<&mut Vec<Quad>>,
    ) -> bool {
        false
    }

    /// The width of a caption on one line, to centre it with the symbol beside it.
    #[cfg(feature = "artwork")]
    fn caption_width(&self, _view: &View<'_>, _button: u32, text: &str) -> f32 {
        font::width(text) as f32
    }

    fn pending(&self) -> bool {
        false
    }

    /// The delegate shows every box, so this walk paints none of them.
    fn composes(&self) -> bool {
        false
    }

    fn replay(&mut self, _frame: &mut Frame, _quads: &[Quad]) {}
}

impl<F: FnMut(u32, Kind, Rect) -> bool> Native for F {
    fn delegate(&mut self, id: u32, kind: Kind, rect: Rect) -> bool {
        self(id, kind, rect)
    }
}

#[cfg(feature = "desktop")]
pub(crate) struct Scoped<F> {
    pub composes: bool,
    pub delegate: F,
}

#[cfg(feature = "desktop")]
impl<F: FnMut(u32, Kind, Rect, Palette) -> bool> Native for Scoped<F> {
    fn delegate_scoped(&mut self, id: u32, kind: Kind, rect: Rect, palette: Palette) -> bool {
        (self.delegate)(id, kind, rect, palette)
    }

    fn composes(&self) -> bool {
        self.composes
    }
}
