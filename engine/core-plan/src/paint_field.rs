macro_rules! paint_fields {
    ($($key:pat => $field:ident,)*) => {
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        pub enum PaintField {
            $($field,)*
            Border(u8),
            Corner(u8),
            VectorMetric(u8),
        }

        /// The physical side/corner order used by Paint. The schema supplies every field name.
        pub fn field<const VECTOR_METRICS: bool>(name: &str) -> Option<PaintField> {
            use PaintField::*;
            Some(match name {
                $($key => $field,)*
                "r" if VECTOR_METRICS => VectorMetric(0),
                "stroke_width" if VECTOR_METRICS => VectorMetric(1),
                "stroke_opacity" if VECTOR_METRICS => VectorMetric(2),
                "cx" if VECTOR_METRICS => VectorMetric(3),
                "cy" if VECTOR_METRICS => VectorMetric(4),
                "x" if VECTOR_METRICS => VectorMetric(5),
                "y" if VECTOR_METRICS => VectorMetric(6),
                "rx" if VECTOR_METRICS => VectorMetric(7),
                "ry" if VECTOR_METRICS => VectorMetric(8),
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
    };
}

paint_fields! {
    "background_color" => Background,
    "object_fit" => ObjectFit,
    "symbol_rendering" => SymbolRendering,
    "symbol_palette" => SymbolPalette,
    "tint_color" => Tint,
    "box_shadow" => Shadows,
    "background_image" => Gradient,
    "z_index" => ZIndex,
    "opacity" => Opacity,
    "press_haptic" => PressHaptic,
    "filter" => ForegroundBlur,
    "fill" => Fill,
    "stroke" => Stroke,
    "translate" => Translate,
    "translate_percent" => TranslatePercent,
    "translate_z" => TranslateZ,
    "scale" => Scale,
    "rotate" => Rotate,
    "transition" | "layout_transition" => Transition,
    "transform_origin" => TransformOrigin,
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
