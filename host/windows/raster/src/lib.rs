//! Draw a compiled vector record into pixels (LLP 1271.003 D2).
//!
//! Curves are flattened at the size drawn, so a drawing is as sharp at 200% as at 100%.
use exact_vector::record::{Align, Cap, Join, Paint, Record, Seg, Shape};
use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Paint as Ink, Path, PathBuilder, Pixmap, PixmapPaint,
    Stroke, StrokeDash, Transform,
};

/// A drawing larger than this on one side is not drawn. A window is at most this large.
pub const LARGEST: u32 = 16384;

/// The colours a record leaves to its host, each `0xRRGGBBAA`.
#[derive(Clone, Debug, Default, Eq, Hash, PartialEq)]
pub struct Inks {
    /// `currentColor` where the drawing sets no colour of its own.
    pub current: u32,
    /// One colour for each of the record's bound values, in their order.
    pub bound: Vec<u32>,
    pub dark: bool,
}

/// Fill `size` pixels with `record`, fitted as its `preserveAspectRatio` says.
/// The result is `0xRRGGBBAA` with straight alpha, row by row from the top left.
pub fn draw(record: &Record, inks: &Inks, size: (u32, u32)) -> Option<Vec<u32>> {
    let (width, height) = size;
    if width.max(height) > LARGEST {
        return None;
    }
    let mut layers = vec![(None, 1.0, Pixmap::new(width, height)?)];
    let mut transforms = Vec::with_capacity(record.nodes.len());
    let base = fitted(record, (width as f32, height as f32))?;
    for (index, node) in record.nodes.iter().enumerate() {
        // Close the translucent groups that this node is outside.
        while layers.last()?.0.is_some_and(|g| !inside(record, index, g)) {
            merge(&mut layers);
        }
        let outer = match node.parent {
            Some(parent) => *transforms.get(usize::from(parent))?,
            None => base,
        };
        let own = node.transform.map_or(Transform::identity(), |m| {
            let [a, b, c, d, e, f] = m;
            Transform::from_row(a, b, c, d, e, f)
        });
        let transform = outer.pre_concat(own);
        transforms.push(transform);
        // Fill and stroke fade together, as one layer (CSS Color 4 §15).
        if node.opacity < 1.0 {
            layers.push((Some(index), node.opacity, Pixmap::new(width, height)?));
        }
        if let Some(shape) = &node.shape {
            shaped(&mut layers.last_mut()?.2, shape, inks, transform);
        }
    }
    while layers.len() > 1 {
        merge(&mut layers);
    }
    let pixels = layers.pop()?.2;
    let straight = pixels.pixels().iter().map(|p| {
        let p = p.demultiply();
        u32::from_be_bytes([p.red(), p.green(), p.blue(), p.alpha()])
    });
    Some(straight.collect())
}

fn inside(record: &Record, mut node: usize, group: usize) -> bool {
    while let Some(parent) = record.nodes[node].parent {
        node = usize::from(parent);
        if node == group {
            return true;
        }
    }
    false
}

fn merge(layers: &mut Vec<(Option<usize>, f32, Pixmap)>) {
    let Some((_, opacity, layer)) = layers.pop() else {
        return;
    };
    if let Some((_, _, below)) = layers.last_mut() {
        let paint = PixmapPaint {
            opacity,
            ..PixmapPaint::default()
        };
        below.draw_pixmap(0, 0, layer.as_ref(), &paint, Transform::identity(), None);
    }
}

/// SVG 2 §8.6, "Computing the equivalent transform of an SVG viewport".
fn fitted(record: &Record, (width, height): (f32, f32)) -> Option<Transform> {
    let Some([x, y, w, h]) = record.view_box else {
        return Some(Transform::identity());
    };
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let (sx, sy) = (width / w, height / h);
    let fit = match record.align {
        Align::None => Transform::from_scale(sx, sy),
        Align::Fit(ax, ay) => {
            let scale = match record.slice {
                true => sx.max(sy),
                false => sx.min(sy),
            };
            let left = (width - w * scale) * f32::from(ax) / 2.0;
            let top = (height - h * scale) * f32::from(ay) / 2.0;
            Transform::from_translate(left, top).pre_scale(scale, scale)
        }
    };
    Some(fit.pre_translate(-x, -y))
}

fn outline(shape: &Shape) -> Option<Path> {
    let mut path = PathBuilder::new();
    for segment in shape.geometry.segments() {
        match segment {
            Seg::Move(x, y) => path.move_to(x, y),
            Seg::Line(x, y) => path.line_to(x, y),
            Seg::Cubic(a, b, c, d, x, y) => path.cubic_to(a, b, c, d, x, y),
            Seg::Close => path.close(),
        }
    }
    path.finish()
}

fn shaped(target: &mut Pixmap, shape: &Shape, inks: &Inks, transform: Transform) {
    let ink = |paint, opacity: f32| {
        let rgba = match paint {
            Paint::None => return None,
            Paint::Current => inks.current,
            Paint::Color { light, dark } => [light, dark][usize::from(inks.dark)],
            Paint::Row(id) => *inks.bound.get(usize::from(id))?,
        };
        let [r, g, b, a] = rgba.to_be_bytes();
        let mut color = Color::from_rgba8(r, g, b, a);
        color.apply_opacity(opacity);
        let mut ink = Ink::default();
        ink.set_color(color);
        Some(ink)
    };
    let Some(path) = outline(shape) else {
        return;
    };
    if let Some(ink) = ink(shape.fill, shape.fill_opacity) {
        let rule = match shape.even_odd {
            true => FillRule::EvenOdd,
            false => FillRule::Winding,
        };
        target.fill_path(&path, &ink, rule, transform, None);
    }
    // The library draws a zero width as a hairline. SVG draws nothing.
    if shape.width <= 0.0 {
        return;
    }
    if let Some(ink) = ink(shape.stroke, shape.stroke_opacity) {
        let stroke = Stroke {
            width: shape.width,
            miter_limit: shape.miter,
            line_cap: match shape.cap {
                Cap::Butt => LineCap::Butt,
                Cap::Round => LineCap::Round,
                Cap::Square => LineCap::Square,
            },
            line_join: match shape.join {
                Join::Miter => LineJoin::Miter,
                Join::Round => LineJoin::Round,
                Join::Bevel => LineJoin::Bevel,
            },
            // Lengths that add to zero draw a solid line (SVG 2 §13.5.6).
            dash: StrokeDash::new(shape.dashes.clone(), shape.dash_offset),
        };
        target.stroke_path(&path, &ink, &stroke, transform, None);
    }
}
