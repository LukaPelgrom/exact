#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PaintField {
    Background,
    ObjectFit,
    SymbolRendering,
    SymbolPalette,
    Tint,
    Shadows,
    Gradient,
    ZIndex,
    Opacity,
    PressHaptic,
    ForegroundBlur,
    Fill,
    Stroke,
    Translate,
    TranslatePercent,
    TranslateZ,
    Scale,
    Rotate,
    Transition,
    TransformOrigin,
    ColorScheme,
    AccentColor,
    CaretColor,
    GlassTint,
    ScrollEdgeEffect,
    PressOpacity,
    PressOpacityTo,
    PressScale,
    PressBackgroundColor,
    Animation,
    ExitAnimation,
    ScrollEdgeHidden,
    Border(u8),
    Corner(u8),
    VectorMetric(u8),
}

impl PaintField {
    #[allow(dead_code)]
    pub fn supports_open_scalar(self) -> bool {
        matches!(
            self,
            Self::Corner(_)
                | Self::VectorMetric(_)
                | Self::ZIndex
                | Self::Opacity
                | Self::Scale
                | Self::Translate
                | Self::TranslatePercent
                | Self::TranslateZ
                | Self::Background
                | Self::AccentColor
                | Self::GlassTint
                | Self::Tint
                | Self::PressOpacity
                | Self::PressOpacityTo
                | Self::PressScale
                | Self::PressBackgroundColor
                | Self::Border(_)
                | Self::Shadows
                | Self::ScrollEdgeEffect
                | Self::ScrollEdgeHidden
        )
    }
}

/// The physical side/corner order used by Paint. The schema supplies every field name.
pub fn field<const VECTOR_METRICS: bool>(name: &str) -> Option<PaintField> {
    use PaintField::*;
    Some(match name {
        "background_color" => Background,
        "background_image" => Gradient,
        "box_shadow" => Shadows,
        "tint_color" => Tint,
        "z_index" => ZIndex,
        "filter" => ForegroundBlur,
        "press_haptic" => PressHaptic,
        "opacity" => Opacity,
        "symbol_rendering" => SymbolRendering,
        "symbol_palette" => SymbolPalette,
        "object_fit" => ObjectFit,
        "fill" => Fill,
        "r" if VECTOR_METRICS => VectorMetric(0),
        "stroke_width" if VECTOR_METRICS => VectorMetric(1),
        "stroke_opacity" if VECTOR_METRICS => VectorMetric(2),
        "cx" if VECTOR_METRICS => VectorMetric(3),
        "cy" if VECTOR_METRICS => VectorMetric(4),
        "x" if VECTOR_METRICS => VectorMetric(5),
        "y" if VECTOR_METRICS => VectorMetric(6),
        "rx" if VECTOR_METRICS => VectorMetric(7),
        "ry" if VECTOR_METRICS => VectorMetric(8),
        "stroke" => Stroke,
        "translate" => Translate,
        "translate_percent" => TranslatePercent,
        "translate_z" => TranslateZ,
        "rotate" => Rotate,
        "transform_origin" => TransformOrigin,
        "transition" | "layout_transition" => Transition,
        "scale" => Scale,
        "color_scheme" => ColorScheme,
        "accent_color" => AccentColor,
        "caret_color" => CaretColor,
        "glass_tint" => GlassTint,
        "scroll_edge_effect" => ScrollEdgeEffect,
        "press_opacity" => PressOpacity,
        "press_opacity_to" => PressOpacityTo,
        "press_scale" => PressScale,
        "press_background_color" => PressBackgroundColor,
        "animation" => Animation,
        "exit_animation" => ExitAnimation,
        "scroll_edge_effect_hidden" => ScrollEdgeHidden,
        "border_color_top" => Border(0),
        "border_color_right" => Border(1),
        "border_color_bottom" => Border(2),
        "border_color_left" => Border(3),
        "border_radius_top_left" => Corner(0),
        "border_radius_top_right" => Corner(1),
        "border_radius_bottom_right" => Corner(2),
        "border_radius_bottom_left" => Corner(3),
        _ => return None,
    })
}
