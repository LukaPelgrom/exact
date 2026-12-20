//! A style row formatted as JSON text, matching the CSS text the web writes.

use crate::{Color, ColorValue, Dimension, Edge, RowValue, StyleId};
use std::fmt::Write as _;

fn write_num(n: f64, out: &mut String) {
    if !n.is_finite() {
        out.push('0');
        return;
    }
    let n = if n == 0.0 { 0.0 } else { n };
    let _ = write!(out, "{}", exact_num::Shortest(n));
}

fn write_hex(c: Color, out: &mut String) {
    if c.a() == 255 {
        let _ = write!(out, "#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b());
    } else {
        let _ = write!(out, "#{:02x}{:02x}{:02x}{:02x}", c.r(), c.g(), c.b(), c.a());
    }
}

fn quote(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Row `row`'s value `v`, as JSON text, onto `out`.
pub fn row_json(row: StyleId, v: RowValue<'_>, out: &mut String) {
    if matches!(row, StyleId::MaxWidth | StyleId::MaxHeight)
        && matches!(v, RowValue::Dimension(Dimension::Auto))
    {
        return out.push_str("\"none\"");
    }
    match v {
        RowValue::Dimension(Dimension::Viewport(unit, n)) => {
            out.push('"');
            write_num(n as f64, out);
            out.push_str(unit.name());
            out.push('"');
        }
        RowValue::Dimension(Dimension::Auto) => out.push_str("\"auto\""),
        RowValue::Dimension(Dimension::Intrinsic(size)) => quote(size.name(), out),
        RowValue::Dimension(Dimension::Points(p)) => write_num(p as f64, out),
        RowValue::Dimension(Dimension::Percent(p)) => {
            out.push('"');
            write_num(p as f64, out);
            out.push_str("%\"");
        }
        RowValue::Dimension(Dimension::Calc(p, plus)) => {
            out.push_str("\"calc(");
            write_num(p as f64, out);
            out.push_str(if plus < 0.0 { "% - " } else { "% + " });
            write_num(plus.abs() as f64, out);
            out.push_str("px)\"");
        }
        RowValue::Dimension(Dimension::Env(edge, offset)) => {
            let edge = match edge {
                Edge::Top => "top",
                Edge::Right => "right",
                Edge::Bottom => "bottom",
                Edge::Left => "left",
            };
            if offset == 0.0 {
                let _ = write!(out, "\"env(safe-area-inset-{edge})\"");
            } else {
                let _ = write!(out, "\"calc(env(safe-area-inset-{edge}) + ");
                write_num(offset as f64, out);
                out.push_str("px)\"");
            }
        }
        RowValue::Dimension(Dimension::Region(region, edge, offset)) => {
            let prefix = region.prefix();
            let edge = edge.name();
            if offset == 0.0 {
                let _ = write!(out, "\"env({prefix}{edge})\"");
            } else {
                let sign = if offset < 0.0 { '-' } else { '+' };
                let _ = write!(out, "\"calc(env({prefix}{edge}) {sign} ");
                write_num(offset.abs() as f64, out);
                out.push_str("px)\"");
            }
        }
        RowValue::Dimension(Dimension::Segment(var, x, y, offset)) => {
            let var = var.name();
            if offset == 0.0 {
                let _ = write!(out, "\"env(viewport-segment-{var} {x} {y})\"");
            } else {
                let sign = if offset < 0.0 { '-' } else { '+' };
                let _ = write!(out, "\"calc(env(viewport-segment-{var} {x} {y}) {sign} ");
                write_num(offset.abs() as f64, out);
                out.push_str("px)\"");
            }
        }
        RowValue::Dimension(Dimension::Compare(c)) => {
            let mut text = String::new();
            c.css(&mut text);
            quote(&text, out)
        }
        RowValue::LineHeight(v) => match v {
            crate::LineHeight::Number(n) => write_num(n as f64, out),
            crate::LineHeight::Normal => out.push_str("\"normal\""),
            crate::LineHeight::Length(n) => {
                out.push('"');
                let _ = write!(out, "{}px\"", exact_num::Shortest32(n));
            }
        },
        RowValue::Number(n) => write_num(n, out),
        RowValue::ColorValue(ColorValue::Fixed(c)) => {
            out.push('"');
            write_hex(c, out);
            out.push('"');
        }
        RowValue::ColorValue(ColorValue::LightDark(l, d)) => {
            out.push_str("\"light-dark(");
            write_hex(l, out);
            out.push_str(", ");
            write_hex(d, out);
            out.push_str(")\"");
        }
        RowValue::ColorValue(ColorValue::Role(id)) => quote(
            crate::style::roles::role_of(id).map_or("transparent", |r| r.name),
            out,
        ),
        RowValue::ColorValue(ColorValue::Platform(id)) => match crate::style::roles::platform(id) {
            Some(p) => quote(&p.text, out),
            None => quote("transparent", out),
        },
        RowValue::ColorValue(ColorValue::Wide(id)) => match crate::style::wide::wide(id) {
            Some(w) => quote(&w.text, out),
            None => quote("transparent", out),
        },
        RowValue::ColorValue(c @ (ColorValue::Moving(..) | ColorValue::Profiled(_))) => {
            let mut text = String::new();
            crate::gradient::color_css(&mut text, c);
            quote(&text, out)
        }
        RowValue::Enum(name) => quote(name, out),
        RowValue::Vec2(v) => {
            out.push('[');
            write_num(v.x as f64, out);
            out.push(',');
            write_num(v.y as f64, out);
            out.push(']');
        }
        RowValue::ClipPath(p) => quote(&p.css(), out),
        RowValue::AspectRatio(r) => quote(&r.css(), out),
        RowValue::DragTimeline(d) => quote(&d.css(), out),
        RowValue::AnimationTimeline(t) => quote(&t.css(), out),
        RowValue::AnimationRange(r) => quote(&r.css(), out),
        RowValue::TimelineScope(s) => quote(&s.css(), out),
        RowValue::TimelineName(n) => quote(&n.css(), out),
        RowValue::ViewTimelineInset(i) => quote(&i.css(), out),
        RowValue::PositionTryFallbacks(s) => quote(&s.css(), out),
        RowValue::BackgroundImage(g) | RowValue::MaskImage(g) => quote(&g.css(), out),
        RowValue::TextShadow(s) => quote(&s.css(), out),
        RowValue::FontVariations(v) => quote(&v.css(), out),
        RowValue::FontFeatures(f) => quote(&f.css(), out),
        RowValue::BoxShadow(s) => quote(&s.css(), out),
        RowValue::CornerShape(c) => quote(&c.css(), out),
        RowValue::RotateAxis(a) => quote(&a.css(), out),
        RowValue::SymbolPalette(p) => quote(&p.css(), out),
        RowValue::ShapeOutside(p) => quote(&p.css(), out),
        RowValue::Transitions(_) => quote("(transition)", out),
        RowValue::Paint(p) => quote(&p.css(), out),
        RowValue::DashArray(d) => quote(&d.css(), out),
        RowValue::Transform(t) => quote(&t.css(), out),
        RowValue::TransformOrigin(t) => quote(&t.css(), out),
        RowValue::PaintOrder(p) => quote(&p.css(), out),
        RowValue::Marker(m) => quote(&m.browser_css(), out),
        RowValue::Filter(f) => quote(&f.css(), out),
        RowValue::BackdropFilter(f) => quote(&f.css(), out),
        RowValue::Animations(a) => quote(&a.css(), out),
        RowValue::Tracks(_) | RowValue::Placement(_) => quote("(grid)", out),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unbounded_maximum_prints_none_as_css_does() {
        let print = |row, v| {
            let mut s = String::new();
            row_json(row, v, &mut s);
            s
        };
        let auto = || RowValue::Dimension(Dimension::Auto);
        assert_eq!(print(StyleId::MaxWidth, auto()), "\"none\"");
        assert_eq!(print(StyleId::MaxHeight, auto()), "\"none\"");
        assert_eq!(print(StyleId::Width, auto()), "\"auto\"");
    }
}
