use exact_gpu_painter::*;
use tiny_skia as sk;
fn path(p: &Path) -> Option<sk::Path> {
    let mut b = sk::PathBuilder::new();
    for v in p.verbs() {
        match *v {
            PathVerb::Move([x, y]) => b.move_to(x, y),
            PathVerb::Line([x, y]) => b.line_to(x, y),
            PathVerb::Quad([x, y], [u, v]) => b.quad_to(x, y, u, v),
            PathVerb::Cubic([x, y], [u, v], [a, c]) => b.cubic_to(x, y, u, v, a, c),
            PathVerb::QuarterArc([x, y], [ax, ay], [bx, by]) => {
                let k = 0.552_284_8;
                b.cubic_to(
                    x + ax + k * bx,
                    y + ay + k * by,
                    x + bx + k * ax,
                    y + by + k * ay,
                    x + bx,
                    y + by,
                )
            }
            PathVerb::Close => b.close(),
        }
    }
    b.finish()
}
fn transform(Transform([a, b, c, d, e, f]): Transform) -> sk::Transform {
    sk::Transform::from_row(a, b, c, d, e, f)
}
fn rule(r: FillRule) -> sk::FillRule {
    match r {
        FillRule::NonZero => sk::FillRule::Winding,
        FillRule::EvenOdd => sk::FillRule::EvenOdd,
    }
}
fn stroke(s: StrokeStyle) -> sk::Stroke {
    sk::Stroke {
        width: s.width,
        miter_limit: s.miter_limit,
        line_cap: match s.cap {
            LineCap::Butt => sk::LineCap::Butt,
            LineCap::Square => sk::LineCap::Square,
            LineCap::Round => sk::LineCap::Round,
        },
        line_join: match s.join {
            LineJoin::Miter => sk::LineJoin::Miter,
            LineJoin::Round => sk::LineJoin::Round,
            LineJoin::Bevel => sk::LineJoin::Bevel,
        },
        dash: None,
    }
}
// Resolve coverage before compositing so coincident shape and clip edges multiply at
// backing-store resolution. A scale of one reads the native CPU rasterizer directly.
fn coverage(
    shape: &Path,
    t: Transform,
    r: FillRule,
    style: Option<&sk::Stroke>,
    size: sk::IntSize,
    scale: u32,
) -> sk::Mask {
    let (w, h) = (size.width(), size.height());
    let mut pix = sk::Pixmap::new(w * scale, h * scale).unwrap();
    let mut white = sk::Paint::default();
    white.set_color_rgba8(255, 255, 255, 255);
    white.anti_alias = true;
    let tx = transform(t).post_scale(scale as f32, scale as f32);
    if let Some(p) = path(shape) {
        if let Some(style) = style {
            pix.stroke_path(&p, &white, style, tx, None)
        } else {
            pix.fill_path(&p, &white, rule(r), tx, None)
        }
    }
    let mut mask = sk::Mask::new(w, h).unwrap();
    let stride = pix.width() as usize;
    for (i, byte) in mask.data_mut().iter_mut().enumerate() {
        let base = (i / w as usize * stride + i % w as usize) * scale as usize;
        let mut sum = 0u32;
        for y in 0..scale as usize {
            let row = base + y * stride;
            sum += pix.pixels()[row..row + scale as usize]
                .iter()
                .map(|p| u32::from(p.alpha()))
                .sum::<u32>();
        }
        *byte = ((sum + scale * scale / 2) / (scale * scale)) as u8;
    }
    mask
}
pub fn reference(list: &PaintList, w: u32, h: u32, scale: u32) -> Vec<u8> {
    let mut dest = sk::Pixmap::new(w, h).unwrap();
    let mut mask = sk::Mask::new(w, h).unwrap();
    mask.data_mut().fill(255);
    let mut stack = vec![];

    let identity = Transform::identity();
    for cmd in &list.0 {
        let solid;
        let (shape, t, color, alpha, op, r, style) = match cmd {
            PainterCommand::Save => {
                stack.push(mask.clone());
                continue;
            }
            PainterCommand::Restore => {
                if let Some(m) = stack.pop() {
                    mask = m
                }
                continue;
            }
            PainterCommand::Draw {
                path,
                rule,
                ink,
                op,
            } => {
                // A solid device draw, as its unpremultiplied colour.
                let [r, g, b, a] = match ink {
                    Ink::Solid(c) => *c,
                    Ink::Floored(c) => c.map(|v| f32::from(v) / 255.),
                    Ink::Shaded(_) => panic!("shaded device draws are read by the Canvas oracle"),
                };
                let un = |c: f32| {
                    if a > 0. {
                        (c / a * 255.).round() as u8
                    } else {
                        0
                    }
                };
                solid = Color {
                    r: un(r),
                    g: un(g),
                    b: un(b),
                    a: (a * 255.).round() as u8,
                };
                (&**path, &identity, &solid, &1., op, *rule, None)
            }
            PainterCommand::Blurred { .. } => {
                panic!("blurred device draws are read by the Canvas oracle")
            }
            PainterCommand::GlyphRuns { .. } | PainterCommand::BlurRect { .. } => {
                panic!("glyph runs and rectangle blurs have no CPU reference")
            }
            PainterCommand::Clip {
                path: p,
                rule: r,
                transform: t,
            } => {
                let c = coverage(p, *t, *r, None, sk::IntSize::from_wh(w, h).unwrap(), scale);
                for (a, b) in mask.data_mut().iter_mut().zip(c.data()) {
                    *a = ((u16::from(*a) * u16::from(*b) + 127) / 255) as u8
                }
                continue;
            }
            PainterCommand::Fill {
                path,
                transform,
                color,
                alpha,
                op,
                rule,
                ..
            } => (path, transform, color, alpha, op, *rule, None),
            PainterCommand::Stroke {
                path,
                transform,
                color,
                alpha,
                op,
                style,
            } => (
                path,
                transform,
                color,
                alpha,
                op,
                FillRule::NonZero,
                Some(stroke(*style)),
            ),
        };
        if shape.verbs().is_empty() {
            continue;
        }
        let mut covered = coverage(
            shape,
            *t,
            r,
            style.as_ref(),
            sk::IntSize::from_wh(w, h).unwrap(),
            scale,
        );
        let mut paint = sk::Paint::default();
        let full = sk::Rect::from_xywh(0., 0., w as f32, h as f32).unwrap();
        if *op == CompositeOp::Copy {
            paint.blend_mode = sk::BlendMode::DestinationOut;
            paint.set_color_rgba8(0, 0, 0, 255);
            dest.fill_rect(full, &paint, sk::Transform::identity(), Some(&mask))
        }

        if op.unbounded() && *op != CompositeOp::Copy {
            // Canvas composes the shape as an image transparent outside it,
            // so the destination is replaced wherever the clip admits.
            let a = color.a as f32 / 255. * alpha;
            let source = [color.r, color.g, color.b].map(|c| c as f32 / 255. * a);
            for (i, px) in dest
                .data_mut()
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .enumerate()
            {
                let (c, m) = (
                    f32::from(covered.data()[i]) / 255.,
                    f32::from(mask.data()[i]) / 255.,
                );
                let d = [0, 1, 2, 3].map(|k| f32::from(px[k]) / 255.);
                let s = [source[0] * c, source[1] * c, source[2] * c, a * c];
                for k in 0..4 {
                    let x = match op {
                        CompositeOp::SourceIn => s[k] * d[3],
                        CompositeOp::SourceOut => s[k] * (1. - d[3]),
                        CompositeOp::DestinationIn => d[k] * s[3],
                        _ => s[k] * (1. - d[3]) + d[k] * s[3],
                    };
                    px[k] = ((d[k] + (x - d[k]) * m) * 255.).round() as u8;
                }
            }
            continue;
        }
        for (i, c) in covered.data_mut().iter_mut().enumerate() {
            let m = mask.data()[i];
            *c = ((u16::from(*c) * u16::from(m) + 127) / 255) as u8
        }
        if op.reads_destination() {
            // tiny-skia's 8-bit pipeline divides by 255 approximately and
            // its non-separable modes are not the specification's: the
            // operators take Compositing and Blending Level 1's arithmetic
            // over tiny-skia's coverage and backdrop.
            let name = crate::blending::OPERATORS[*op as usize - CompositeOp::Multiply as usize];
            let cs = [color.r, color.g, color.b].map(|c| f64::from(c) / 255.);
            let a_s = f64::from(color.a) / 255. * f64::from(*alpha);
            for (i, px) in dest
                .data_mut()
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .enumerate()
            {
                let c = f64::from(covered.data()[i]) / 255.;
                let (cb, ab) = crate::blending::unpremultiply([px[0], px[1], px[2], px[3]]);
                let out = crate::blending::composite(name, cs, a_s, cb, ab, c);
                px.copy_from_slice(&crate::blending::stored(out));
            }
            continue;
        }
        paint.set_color(
            sk::Color::from_rgba(
                color.r as f32 / 255.,
                color.g as f32 / 255.,
                color.b as f32 / 255.,
                color.a as f32 / 255. * alpha,
            )
            .unwrap(),
        );
        paint.blend_mode = match op {
            CompositeOp::Copy => sk::BlendMode::Plus,
            CompositeOp::SourceOver => sk::BlendMode::SourceOver,
            CompositeOp::DestinationOut => sk::BlendMode::DestinationOut,
            CompositeOp::SourceAtop => sk::BlendMode::SourceAtop,
            CompositeOp::DestinationOver => sk::BlendMode::DestinationOver,
            CompositeOp::Lighter => sk::BlendMode::Plus,
            CompositeOp::Xor => sk::BlendMode::Xor,
            CompositeOp::Screen => sk::BlendMode::Screen,
            CompositeOp::SourceIn => sk::BlendMode::SourceIn,
            CompositeOp::SourceOut => sk::BlendMode::SourceOut,
            CompositeOp::DestinationIn => sk::BlendMode::DestinationIn,
            CompositeOp::DestinationAtop => sk::BlendMode::DestinationAtop,
            CompositeOp::Multiply => sk::BlendMode::Multiply,
            CompositeOp::Overlay => sk::BlendMode::Overlay,
            CompositeOp::Darken => sk::BlendMode::Darken,
            CompositeOp::Lighten => sk::BlendMode::Lighten,
            CompositeOp::ColorDodge => sk::BlendMode::ColorDodge,
            CompositeOp::ColorBurn => sk::BlendMode::ColorBurn,
            CompositeOp::HardLight => sk::BlendMode::HardLight,
            CompositeOp::SoftLight => sk::BlendMode::SoftLight,
            CompositeOp::Difference => sk::BlendMode::Difference,
            CompositeOp::Exclusion => sk::BlendMode::Exclusion,
            CompositeOp::Hue => sk::BlendMode::Hue,
            CompositeOp::Saturation => sk::BlendMode::Saturation,
            CompositeOp::Color => sk::BlendMode::Color,
            CompositeOp::Luminosity => sk::BlendMode::Luminosity,
        };
        dest.fill_rect(full, &paint, sk::Transform::identity(), Some(&covered));
    }
    let mut bytes = dest.take();
    for p in bytes.as_chunks_mut::<4>().0 {
        p.swap(0, 2)
    }
    bytes
}

// Classify pixel centers from the input geometry, independently of either image.
pub fn edge_pixels(list: &PaintList, width: u32, height: u32) -> Vec<bool> {
    let scaled = |mut p: sk::Point, k: f32| {
        p.scale(k);
        p
    };
    let mut edges = vec![false; (width * height) as usize];
    let mut mark = |a: sk::Point, b: sk::Point| {
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let length = dx * dx + dy * dy;
        for y in ((a.y.min(b.y) - 1.5) as u32)..(((a.y.max(b.y) + 1.5) as u32 + 1).min(height)) {
            for x in ((a.x.min(b.x) - 1.5) as u32)..(((a.x.max(b.x) + 1.5) as u32 + 1).min(width)) {
                let (px, py) = (x as f32 + 0.5 - a.x, y as f32 + 0.5 - a.y);
                let t = if length == 0. {
                    0.
                } else {
                    ((px * dx + py * dy) / length).clamp(0., 1.)
                };
                if (px - t * dx).powi(2) + (py - t * dy).powi(2) <= 1. {
                    edges[(y * width + x) as usize] = true
                }
            }
        }
    };
    for cmd in &list.0 {
        let (geometry, t) = match cmd {
            PainterCommand::Fill {
                path: p,
                transform: t,
                ..
            }
            | PainterCommand::Clip {
                path: p,
                transform: t,
                ..
            } => (path(p), t),
            PainterCommand::Stroke {
                path: p,
                transform: t,
                style,
                ..
            } => (path(p).and_then(|p| p.stroke(&stroke(*style), 32.)), t),
            PainterCommand::Draw { path: p, .. } => (path(p), &Transform::identity()),
            _ => continue,
        };
        let Some(p) = geometry.and_then(|p| p.transform(transform(*t))) else {
            continue;
        };
        let mut start = sk::Point::default();
        let mut current = start;
        for v in p.segments() {
            use sk::PathSegment::*;
            let (b, c, d) = match v {
                MoveTo(p) => {
                    start = p;
                    current = p;
                    continue;
                }
                LineTo(p) => {
                    mark(current, p);
                    current = p;
                    continue;
                }
                Close => {
                    mark(current, start);
                    current = start;
                    continue;
                }
                QuadTo(b, d) => (
                    current + scaled(b - current, 2. / 3.),
                    d + scaled(b - d, 2. / 3.),
                    d,
                ),
                CubicTo(b, c, d) => (b, c, d),
            };
            let a = current;
            for i in 1..=64 {
                let t = i as f32 / 64.;
                let q = 1. - t;
                let next = scaled(a, q * q * q)
                    + scaled(b, 3. * q * q * t)
                    + scaled(c, 3. * q * t * t)
                    + scaled(d, t * t * t);
                mark(current, next);
                current = next
            }
        }
    }
    edges
}
