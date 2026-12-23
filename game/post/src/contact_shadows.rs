use super::*;
use exact_game_render_core::Blend;

/// Opt-in screen-space contact shadows marching reverse-Z scene depth toward the sun
/// (`LLP 1232.000 D5`). Grounds small props, foliage, curbs, and architectural edges
/// at sub-texel shadow-map scale. Zero linked or runtime cost when unregistered (`P9`).
///
/// Radiometric contract (`LLP 1232.000 D5`): modulates the already-lit linear HDR
/// scene buffer (`colour.rgb`, calibrated in physical `cd/m²` across day through night)
/// directly without a separate emissive G-buffer mask.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct ContactShadows {
    /// Direction the sun's light travels (same convention as `Sun::direction`).
    pub sun_direction: [f32; 3],
    /// Maximum world-space raymarch distance in metres (`0.01..=5.0`, default `0.35`).
    #[hint(0.05..=2.0, step = 0.05, group = "contact-shadows")]
    pub max_distance: f32,
    /// Depth slab thickness in metres (`0.002..=1.0`, default `0.06`).
    #[hint(0.01..=0.5, step = 0.01, group = "contact-shadows")]
    pub thickness: f32,
    /// Maximum darkening strength (`0.0..=1.0`, default `0.55`).
    #[hint(0.0..=1.0, step = 0.05, group = "contact-shadows")]
    pub strength: f32,
    /// Camera distance where fadeout begins in metres (`>= 0.0`, default `15.0`).
    pub fade_start: f32,
    /// Camera distance where contact shadows reach zero (`> fade_start`, default `30.0`).
    pub fade_end: f32,
    /// Number of raymarch steps (`4..=24`, default `12`).
    pub steps: u32,
}

impl ContactShadows {
    /// Default contact shadows directed opposite to `sun_direction` (the light travel vector).
    pub fn sun(sun_direction: [f32; 3]) -> Self {
        Self {
            sun_direction,
            max_distance: 0.35,
            thickness: 0.06,
            strength: 0.55,
            fade_start: 15.0,
            fade_end: 30.0,
            steps: 12,
        }
    }

    pub fn max_distance(mut self, metres: f32) -> Self {
        self.max_distance = metres;
        self
    }

    pub fn thickness(mut self, metres: f32) -> Self {
        self.thickness = metres;
        self
    }

    pub fn strength(mut self, strength: f32) -> Self {
        self.strength = strength;
        self
    }

    pub fn fade(mut self, start: f32, end: f32) -> Self {
        self.fade_start = start;
        self.fade_end = end;
        self
    }

    pub fn steps(mut self, steps: u32) -> Self {
        self.steps = steps;
        self
    }
}

impl Default for ContactShadows {
    fn default() -> Self {
        Self::sun([-0.4, -0.8, -0.4])
    }
}

components! { looks: [ContactShadows], }
pub use self::list as contact_shadows_list;

const CS_STEPS: [EffectStep; 2] = [
    EffectStep {
        fragment: "cs_trace",
        reads: [&["post.depth"]; 3],
        target: Some(("cs.raw", 1)),
        level: 1,
        filtered: false,
        blend: Blend::Opaque,
    },
    EffectStep {
        fragment: "cs_composite",
        reads: [
            &["post.scene", "post.depth", "cs.raw"],
            &["post.a", "post.depth", "cs.raw"],
            &["post.b", "post.depth", "cs.raw"],
        ],
        target: None,
        level: 1,
        filtered: false,
        blend: Blend::Opaque,
    },
];

impl Effect for ContactShadows {
    const DEPTH: bool = true;
    const GLOBALS: bool = true;
    const NAME: &'static str = "contact-shadows";
    const STEPS: Option<&'static EffectSteps> = Some(&EffectSteps {
        vertex: "post_vertex",
        single: "cs_single",
        steps: &CS_STEPS,
    });
    // At screen centre both NDC coordinates vanish. Skipping post_world_at there
    // keeps the call depth within four levels on mobile Vulkan (LLP 1232.003 D3).
    const WGSL: &'static str = include_str!("contact_shadows.wgsl");
    const FIELDS: &'static [SnippetField] = &[
        SnippetField {
            name: "sun_direction",
            blend: ParameterKind::Blend,
        },
        SnippetField {
            name: "max_distance",
            blend: ParameterKind::Blend,
        },
        SnippetField {
            name: "thickness",
            blend: ParameterKind::Blend,
        },
        SnippetField {
            name: "strength",
            blend: ParameterKind::Blend,
        },
        SnippetField {
            name: "fade_start",
            blend: ParameterKind::Blend,
        },
        SnippetField {
            name: "fade_end",
            blend: ParameterKind::Blend,
        },
        SnippetField {
            name: "steps",
            blend: ParameterKind::Step,
        },
    ];
    fn parameters(&self, out: &mut Parameters) {
        out.vec3(self.sun_direction);
        out.f32(self.max_distance);
        out.f32(self.thickness);
        out.f32(self.strength);
        out.f32(self.fade_start);
        out.f32(self.fade_end);
        out.step(self.steps);
    }
}
