//! CSS Values 4 §10.13: serialize a math function, and a calculation tree,
//! as a specified value. Numbers are written in their shortest form that
//! reads back as the same `f64`, never in scientific notation, rather than
//! rounded to CSSOM's six decimals, so the text is the tree.

use super::{EnvTerm, Node, Unit};
use std::fmt::Write as _;

/// "Serialize a math function" whose tree is `root`.
pub(super) fn math_function(root: &Node, out: &mut String) {
    match root {
        Node::Min(c) | Node::Max(c) => {
            out.push_str(if matches!(root, Node::Min(_)) {
                "min("
            } else {
                "max("
            });
            arguments(c.iter().map(Some), out);
            out.push(')');
        }
        Node::Clamp(c) => {
            out.push_str("clamp(");
            arguments(c.iter().map(Option::as_ref), out);
            out.push(')');
        }
        // A non-math function as normal
        Node::Env(..) => tree(root, out, true),
        _ => {
            out.push_str("calc(");
            tree(root, out, false);
            out.push(')');
        }
    }
}

/// A function's arguments, each without the parentheses around it, `none`
/// for an absent one.
fn arguments<'a>(args: impl Iterator<Item = Option<&'a Node>>, out: &mut String) {
    for (i, a) in args.enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        match a {
            Some(a) => tree(a, out, false),
            None => out.push_str("none"),
        }
    }
}

/// "Serialize a calculation tree", omitting the outer parentheses when `wrap` is false.
fn tree(n: &Node, out: &mut String, wrap: bool) {
    match n {
        Node::Value(v, unit) => value(*v, *unit, out, wrap),
        Node::Env(term) => env(*term, out),
        Node::Min(_) | Node::Max(_) | Node::Clamp(_) => math_function(n, out),
        Node::Negate(c) => {
            if wrap {
                out.push('(');
            }
            out.push_str("-1 * ");
            tree(c, out, true);
            if wrap {
                out.push(')');
            }
        }
        Node::Invert(c) => {
            if wrap {
                out.push('(');
            }
            out.push_str("1 / ");
            tree(c, out, true);
            if wrap {
                out.push(')');
            }
        }
        Node::Sum(c) => {
            if wrap {
                out.push('(');
            }
            for (i, child) in c.iter().enumerate() {
                match child {
                    _ if i == 0 => tree(child, out, true),
                    Node::Negate(g) => {
                        out.push_str(" - ");
                        tree(g, out, true);
                    }
                    Node::Value(v, unit) if v.is_sign_negative() && !v.is_nan() && *v != 0.0 => {
                        out.push_str(" - ");
                        value(-v, *unit, out, true);
                    }
                    _ => {
                        out.push_str(" + ");
                        tree(child, out, true);
                    }
                }
            }
            if wrap {
                out.push(')');
            }
        }
        Node::Product(c) => {
            if wrap {
                out.push('(');
            }
            for (i, child) in c.iter().enumerate() {
                match child {
                    _ if i == 0 => tree(child, out, true),
                    Node::Invert(g) => {
                        out.push_str(" / ");
                        tree(g, out, true);
                    }
                    _ => {
                        out.push_str(" * ");
                        tree(child, out, true);
                    }
                }
            }
            if wrap {
                out.push(')');
            }
        }
    }
}

/// `env()` without a fallback, as CSS writes it, or a local inset's `var()`.
pub(super) fn env(term: EnvTerm, out: &mut String) {
    use super::super::env::InlineInset;
    let inset = match term {
        EnvTerm::WindowInset(screen, edge, fallback) => {
            Some((InlineInset::Window { screen }, edge.name(), fallback))
        }
        EnvTerm::Inline(source, end, fallback) => {
            Some((source, if end { "end" } else { "start" }, fallback))
        }
        _ => None,
    };
    if let Some((source, side, fallback)) = inset {
        out.push_str("var(--");
        out.push_str(source.prefix());
        out.push_str(side);
        if let Some(bits) = fallback {
            let _ = write!(out, ", {}px", f32::from_bits(bits));
        }
        out.push(')');
        return;
    }
    if let EnvTerm::Bar(end) = term {
        out.push_str("var(");
        out.push_str(super::super::env::BAR_INSETS[usize::from(end)]);
        out.push(')');
        return;
    }
    if term == EnvTerm::KeyboardBottom {
        out.push_str("var(");
        out.push_str(super::super::env::KEYBOARD_BOTTOM);
        out.push(')');
        return;
    }
    if let EnvTerm::LocalRegion(region, edge) = term {
        out.push_str("var(-");
        out.push_str(region.prefix());
        out.push_str(edge.name());
        out.push(')');
        return;
    }
    if let EnvTerm::Local(edge) = term {
        out.push_str("var(");
        out.push_str(super::super::env::LOCAL_PREFIX);
        out.push_str(edge.name());
        out.push(')');
        return;
    }
    out.push_str("env(");
    match term {
        EnvTerm::InputPx => unreachable!("binding inputs exist only during linking"),
        EnvTerm::Inset(edge) => {
            out.push_str("safe-area-inset-");
            out.push_str(edge.name());
        }
        EnvTerm::Segment(var, x, y) => {
            use std::fmt::Write as _;
            let _ = write!(out, "viewport-segment-{} {x} {y}", var.name());
        }
        EnvTerm::Region(region, edge) => {
            out.push_str(region.prefix());
            out.push_str(edge.name());
        }
        EnvTerm::TitleBar(var) => {
            out.push_str(super::super::env::TitleBarVar::PREFIX);
            out.push_str(var.name());
        }
        EnvTerm::TitleBarOr(var, percent, px) => {
            out.push_str(super::super::env::TitleBarVar::PREFIX);
            out.push_str(var.name());
            out.push_str(", ");
            match f32::from_bits(percent) {
                0. => value(f64::from(f32::from_bits(px)), Unit::Px, out, true),
                p => value(f64::from(p), Unit::Percent, out, true),
            }
        }
        EnvTerm::Inline(..)
        | EnvTerm::Bar(_)
        | EnvTerm::KeyboardBottom
        | EnvTerm::Local(_)
        | EnvTerm::LocalRegion(..)
        | EnvTerm::WindowInset(..) => {
            unreachable!("written as var() above")
        }
    }
    out.push(')');
}

/// A numeric value as CSS writes it; an infinity or a NaN, which no
/// number token spells, as the product §10.13 writes for it.
fn value(v: f64, unit: Unit, out: &mut String, wrap: bool) {
    let keyword = if v.is_nan() {
        "NaN"
    } else if v == f64::INFINITY {
        "infinity"
    } else if v == f64::NEG_INFINITY {
        "-infinity"
    } else if v == 0.0 && v.is_sign_negative() {
        // A zero as written is unsigned; one arithmetic made negative is
        // written as the product that makes it
        if wrap {
            out.push('(');
        }
        out.push_str("-1 * 0");
        out.push_str(unit.name());
        if wrap {
            out.push(')');
        }
        return;
    } else {
        let _ = write!(out, "{}", exact_num::Shortest(v));
        out.push_str(unit.name());
        return;
    };
    if unit == Unit::Number {
        out.push_str(keyword);
        return;
    }
    if wrap {
        out.push('(');
    }
    out.push_str(keyword);
    out.push_str(" * 1");
    out.push_str(unit.name());
    if wrap {
        out.push(')');
    }
}
