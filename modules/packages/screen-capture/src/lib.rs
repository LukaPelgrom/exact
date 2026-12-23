//! Physical desktop pixels throughout. Right and bottom edges are exclusive.

#[cfg(windows)]
mod capture;
#[cfg(windows)]
pub use capture::{Capture, Consent};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn pixel(self, x: i32, y: i32) -> Option<(u32, u32)> {
        ((self.left..self.right).contains(&x) && (self.top..self.bottom).contains(&y))
            .then(|| (x.abs_diff(self.left), y.abs_diff(self.top)))
    }

    /// Clip a desktop selection to this display and translate to texture coordinates.
    pub fn crop(self, selection: Rect) -> Option<Rect> {
        let left = self.left.max(selection.left);
        let top = self.top.max(selection.top);
        let right = self.right.min(selection.right);
        let bottom = self.bottom.min(selection.bottom);
        (left < right && top < bottom).then_some(Rect {
            left: left.checked_sub(self.left)?,
            top: top.checked_sub(self.top)?,
            right: right.checked_sub(self.left)?,
            bottom: bottom.checked_sub(self.top)?,
        })
    }
}

pub struct Still {
    pub bounds: Rect,
    pub dpi: u32,
    /// Top down with four bytes per pixel and no row padding.
    pub bgra: Vec<u8>,
}

impl Still {
    /// Convert a display-local overlay edge in 96-DPI units to desktop pixels.
    /// Convert each drag endpoint on its own display before clipping the selection.
    pub fn desktop_edge(&self, x: f64, y: f64) -> Option<(i32, i32)> {
        let edge = |origin: i32, end: i32, value: f64| {
            let pixels = (value * f64::from(self.dpi) / 96.0).round();
            let position = f64::from(origin) + pixels;
            (f64::from(origin)..=f64::from(end))
                .contains(&position)
                .then_some(position as i32)
        };
        Some((
            edge(self.bounds.left, self.bounds.right, x)?,
            edge(self.bounds.top, self.bounds.bottom, y)?,
        ))
    }
}

pub struct Snapshot {
    pub pointer: (i32, i32),
    pub displays: Vec<Still>,
}

#[cfg(test)]
mod tests;
