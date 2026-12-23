use super::*;
use exact_game_render_core::Blend;

/// Screen-space ambient occlusion from scene depth in linear light.
///
/// Radiometric contract (`LLP 1232.000 D5`): modulates the already-lit linear HDR
/// scene buffer (`colour.rgb`, calibrated in physical `cd/m²` across day through night)
/// directly without a separate emissive G-buffer mask.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct AmbientOcclusion {
    /// Occlusion strength (`0.0` disables darkening, `0.8`–`1.2` for typical scenes).
    #[hint(0.0..=2.0, step = 0.05, group = "ao")]
    pub intensity: f32,
    /// World-space sampling radius in metres.
    #[hint(0.05..=2.0, step = 0.05, group = "ao")]
    pub radius: f32,
    /// Normal cosine bias that prevents flat-surface self-occlusion.
    #[hint(0.0..=0.5, step = 0.01, group = "ao")]
    pub bias: f32,
    /// Number of spiral depth taps per pixel (4..=16; 8 = Low, 12 = Medium, 16 = High).
    pub samples: u32,
}

impl AmbientOcclusion {
    pub fn low() -> Self {
        Self {
            intensity: 0.85,
            radius: 0.55,
            bias: 0.08,
            samples: 8,
        }
    }

    pub fn medium() -> Self {
        Self {
            intensity: 0.95,
            radius: 0.6,
            bias: 0.08,
            samples: 12,
        }
    }

    pub fn high() -> Self {
        Self {
            intensity: 1.0,
            radius: 0.65,
            bias: 0.08,
            samples: 16,
        }
    }
}

impl Default for AmbientOcclusion {
    fn default() -> Self {
        Self::medium()
    }
}

components! { looks: [AmbientOcclusion], }
pub use self::list as ao_list;

const AO_STEPS: [EffectStep; 3] = [
    EffectStep {
        fragment: "ao_trace",
        reads: [&["post.depth"]; 3],
        target: Some(("ao.raw", 1)),
        level: 1,
        filtered: false,
        blend: Blend::Opaque,
    },
    EffectStep {
        fragment: "ao_blur_h",
        reads: [&["ao.raw"]; 3],
        target: Some(("ao.blur", 1)),
        level: 1,
        filtered: false,
        blend: Blend::Opaque,
    },
    EffectStep {
        fragment: "ao_composite",
        reads: [
            &["post.scene", "post.depth", "ao.blur"],
            &["post.a", "post.depth", "ao.blur"],
            &["post.b", "post.depth", "ao.blur"],
        ],
        target: None,
        level: 1,
        filtered: false,
        blend: Blend::Opaque,
    },
];

impl Effect for AmbientOcclusion {
    const DEPTH: bool = true;
    const GLOBALS: bool = true;
    const NAME: &'static str = "ambient-occlusion";
    const STEPS: Option<&'static EffectSteps> = Some(&EffectSteps {
        vertex: "post_vertex",
        single: "ao_single",
        steps: &AO_STEPS,
    });
    const WGSL: &'static str = include_str!("ao.wgsl");
    const FIELDS: &'static [SnippetField] = &[
        SnippetField {
            name: "intensity",
            blend: ParameterKind::Blend,
        },
        SnippetField {
            name: "radius",
            blend: ParameterKind::Blend,
        },
        SnippetField {
            name: "bias",
            blend: ParameterKind::Blend,
        },
        SnippetField {
            name: "samples",
            blend: ParameterKind::Step,
        },
    ];
    fn parameters(&self, out: &mut Parameters) {
        out.f32(self.intensity);
        out.f32(self.radius);
        out.f32(self.bias);
        out.step(self.samples);
    }
}
