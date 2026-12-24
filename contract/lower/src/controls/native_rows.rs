//! What a native button's box may carry, and the literals its values can be.

use contract_syntax::Expr;
use exact_kernel_style::StyleId;

/// The style rows a native button's box may carry (LLP 1069.011 D6): where it
/// sits and how big it is, whether it shows (`display` is checked to be its
/// own `flex` or `none`), its opacity and transforms, its clip, its accent,
/// and `outline: none`, which takes the platform's focus ring off (LLP 1104
/// D6). Its semantic content rows are LLP 1069.011.001 D2–D9, D14–D17;
/// chrome and arbitrary inner layout remain the platform's to draw.
pub(super) const NATIVE_ROWS: &[StyleId] = &[
    StyleId::ControlSize,
    StyleId::ControlCornerStyle,
    StyleId::FlexDirection,
    StyleId::RowGap,
    StyleId::ColumnGap,
    StyleId::AlignItems,
    StyleId::JustifyContent,
    StyleId::FontSize,
    StyleId::FontWeight,
    StyleId::FontFamily,
    StyleId::WhiteSpace,
    StyleId::LineClamp,
    StyleId::TextAlign,
    StyleId::TextColor,
    StyleId::BorderRadiusTopLeft,
    StyleId::BorderRadiusTopRight,
    StyleId::BorderRadiusBottomRight,
    StyleId::BorderRadiusBottomLeft,
    StyleId::PaddingTop,
    StyleId::PaddingRight,
    StyleId::PaddingBottom,
    StyleId::PaddingLeft,
    StyleId::PointerEvents,
    StyleId::Width,
    StyleId::Height,
    StyleId::MinWidth,
    StyleId::MinHeight,
    StyleId::MaxWidth,
    StyleId::MaxHeight,
    StyleId::MarginTop,
    StyleId::MarginRight,
    StyleId::MarginBottom,
    StyleId::MarginLeft,
    StyleId::AlignSelf,
    StyleId::FlexGrow,
    StyleId::FlexShrink,
    StyleId::FlexBasis,
    StyleId::PositionType,
    StyleId::Top,
    StyleId::Right,
    StyleId::Bottom,
    StyleId::Left,
    StyleId::InsetBlockStart,
    StyleId::InsetBlockEnd,
    StyleId::InsetInlineStart,
    StyleId::InsetInlineEnd,
    StyleId::AspectRatio,
    StyleId::Display,
    StyleId::ZIndex,
    StyleId::GridColumn,
    StyleId::GridRow,
    StyleId::Opacity,
    StyleId::Visibility,
    StyleId::Translate,
    StyleId::TranslateVelocity,
    StyleId::TranslatePercent,
    StyleId::TranslateZ,
    StyleId::Scale,
    StyleId::Rotate,
    StyleId::RotateAxis,
    StyleId::Transform,
    StyleId::TransformOrigin,
    StyleId::ClipPath,
    StyleId::AccentColor,
    StyleId::OutlineStyle,
    StyleId::Appearance,
    StyleId::Transition,
    StyleId::Animation,
    StyleId::ExitAnimation,
    StyleId::PressHaptic,
    StyleId::PressScale,
    StyleId::PressOpacity,
    StyleId::PressOpacityTo,
    StyleId::PressBackgroundColor,
    StyleId::PressColor,
];

/// Whether a native button's box may carry row `id` ([`NATIVE_ROWS`]): what
/// a library control's `control` group takes (LLP 1139 D6).
pub(crate) fn native_row(id: StyleId) -> bool {
    NATIVE_ROWS.contains(&id)
}

/// The motion a native button may carry: its opacity and transforms.
pub(super) fn native_motion(p: exact_motion::Property) -> bool {
    use exact_motion::Property as P;
    matches!(p, P::Opacity | P::Translate | P::Scale | P::Rotate)
}

/// Whether a value can be empty: a blank literal, `none`, or an arm of a
/// choice that is one.
pub(super) fn may_be_empty(e: &Expr) -> bool {
    match e {
        Expr::Str(s, _) => s.trim().is_empty(),
        Expr::None(_) => true,
        Expr::Ternary(_, a, b, _) => may_be_empty(a) || may_be_empty(b),
        Expr::Typed(x, _, _) | Expr::Let { body: x, .. } => may_be_empty(x),
        _ => false,
    }
}

/// Whether a value is always empty: every arm blank or `none`.
pub(super) fn always_empty(e: &Expr) -> bool {
    match e {
        Expr::Str(s, _) => s.trim().is_empty(),
        Expr::None(_) => true,
        Expr::Ternary(_, a, b, _) => always_empty(a) && always_empty(b),
        Expr::Typed(x, _, _) | Expr::Let { body: x, .. } => always_empty(x),
        _ => false,
    }
}

/// Every literal a value can be: itself, or each arm of a choice.
pub(super) fn literals(e: &Expr) -> Option<Vec<&str>> {
    match e {
        Expr::Str(s, _) => Some(vec![s.as_str()]),
        Expr::Ternary(_, a, b, _) => {
            let mut out = literals(a)?;
            out.extend(literals(b)?);
            Some(out)
        }
        Expr::Let { body, .. } => literals(body),
        _ => None,
    }
}

pub(super) fn button_line_clamp_ok(e: &Expr) -> bool {
    match e {
        Expr::Number(n, _) => *n == 0.0 || *n == 1.0,
        Expr::None(_) => true,
        Expr::Str(s, _) => matches!(s.trim(), "none" | "0" | "1"),
        Expr::Ternary(_, a, b, _) => button_line_clamp_ok(a) && button_line_clamp_ok(b),
        Expr::Let { body, .. } | Expr::Typed(body, _, _) => button_line_clamp_ok(body),
        _ => false,
    }
}
