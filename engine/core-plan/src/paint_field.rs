// Admission and product generation share the style names and the fields
// whose values can be read without a closed table of alternatives.
macro_rules! paint_fields {
    ($($name:pat => $field:ident($mode:ident),)*) => {
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        pub enum PaintField {
            $($field,)*
            Border(u8),
            Corner(u8),
            VectorMetric(u8),
        }

        impl PaintField {
            #[allow(dead_code)]
            pub fn supports_open_scalar(self) -> bool {
                match self {
                    $(Self::$field => paint_fields!(@open $mode),)*
                    Self::Border(_) | Self::Corner(_) | Self::VectorMetric(_) => true,
                }
            }
        }

        pub fn field<const VECTOR_METRICS: bool>(name: &str) -> Option<PaintField> {
            use PaintField::*;
            Some(match name {
                $($name => $field,)*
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
    (@open open) => { true };
    (@open closed) => { false };
}

paint_fields! {
    "background_color" => Background(open),
    "object_fit" => ObjectFit(closed),
    "symbol_rendering" => SymbolRendering(closed),
    "symbol_palette" => SymbolPalette(closed),
    "tint_color" => Tint(open),
    "box_shadow" => Shadows(open),
    "background_image" => Gradient(closed),
    "z_index" => ZIndex(open),
    "opacity" => Opacity(open),
    "press_haptic" => PressHaptic(closed),
    "filter" => ForegroundBlur(closed),
    "fill" => Fill(closed),
    "stroke" => Stroke(closed),
    "translate" => Translate(open),
    "translate_percent" => TranslatePercent(open),
    "translate_z" => TranslateZ(open),
    "scale" => Scale(open),
    "rotate" => Rotate(closed),
    "transition" | "layout_transition" => Transition(closed),
    "transform_origin" => TransformOrigin(closed),
    "color_scheme" => ColorScheme(closed),
    "accent_color" => AccentColor(open),
    "caret_color" => CaretColor(closed),
    "glass_tint" => GlassTint(open),
    "scroll_edge_effect" => ScrollEdgeEffect(open),
    "press_opacity" => PressOpacity(open),
    "press_opacity_to" => PressOpacityTo(open),
    "press_scale" => PressScale(open),
    "press_background_color" => PressBackgroundColor(open),
    "animation" => Animation(closed),
    "exit_animation" => ExitAnimation(closed),
    "scroll_edge_effect_hidden" => ScrollEdgeHidden(open),
}
