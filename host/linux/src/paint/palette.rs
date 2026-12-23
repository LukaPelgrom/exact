//! The colours a subtree takes from its colour scheme, accent and theme.
use super::*;

/// The system's high contrast colours in RGBA (LLP 1271.005 D4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Contrast {
    pub window: u32,
    pub text: u32,
    pub link: u32,
    pub disabled: u32,
    pub button: u32,
    pub button_text: u32,
    pub highlight: u32,
    pub highlight_text: u32,
}

/// A part of a control that the painter colours itself.
#[derive(Clone, Copy)]
pub enum Tone {
    Ground,
    Edge,
    Quiet,
    Accent,
    Mark,
}

/// The worker selects colors before handing a frame to the display.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Palette {
    pub(crate) dark: bool,
    pub(crate) styled: bool,
    pub(crate) accent: Option<[u32; 2]>,
    pub(crate) caret: Option<[u32; 2]>,
    pub(crate) system_accent: Option<u32>,
    #[cfg(feature = "contrast")]
    pub(crate) contrast: Option<Contrast>,
}

/// A control with the host's look shows the focus in reverse, not with a ring.
pub(super) const REVERSED: bool = !cfg!(feature = "contrast");

impl Palette {
    pub fn canvas(self) -> u32 {
        self.role(exact_scene::ColourRole::Canvas).unwrap()
    }

    pub(crate) fn canvas_text(self) -> u32 {
        self.role(exact_scene::ColourRole::CanvasText).unwrap()
    }

    pub(crate) fn at(
        self,
        scene: &Snapshot,
        companion: &TerminalCompanion,
        node: Option<u32>,
    ) -> Self {
        if companion.scopes.is_empty() {
            return self;
        }
        let path: Vec<_> = std::iter::successors(node, |&id| scene.parent(id)).collect();
        path.into_iter()
            .rev()
            .fold(self, |p, id| p.enter(companion, id))
    }

    pub fn enter(mut self, companion: &TerminalCompanion, node: u32) -> Self {
        use exact_core_plan::paint::ScopeColor;
        let Some(scope) = companion.scopes.get(&node) else {
            return self;
        };
        if let Some(dark) = scope.dark {
            self.dark = dark;
            self.styled = true;
        }
        self.accent = match scope.accent {
            ScopeColor::Inherit => self.accent,
            ScopeColor::Auto => self.system_accent.map(|color| [color; 2]),
            ScopeColor::Pair(pair) => Some(pair),
        };
        self.caret = match scope.caret {
            ScopeColor::Inherit => self.caret,
            ScopeColor::Auto => None,
            ScopeColor::Pair(pair) => Some(pair),
        };
        self
    }

    /// The system's colours, when it asks for them over the app's.
    #[inline]
    pub fn contrast(self) -> Option<Contrast> {
        #[cfg(feature = "contrast")]
        return self.contrast;
        #[cfg(not(feature = "contrast"))]
        None
    }

    /// The colour of a control's part. `pair` holds the light and the dark one.
    pub fn tone(self, tone: Tone, pair: [u32; 2]) -> u32 {
        self.contrast().map_or_else(
            || self.pick(pair),
            |c| match tone {
                Tone::Ground => c.window,
                Tone::Edge => c.text,
                Tone::Quiet => c.disabled,
                Tone::Accent => c.highlight,
                Tone::Mark => c.highlight_text,
            },
        )
    }

    /// The ground, the text and the edge of a control that has the host's look.
    /// `field` is the palette of a field that shows its text in the page's font.
    pub(super) fn face(self, field: bool, shown: Option<Self>, disabled: bool) -> [u32; 3] {
        if !field && cfg!(feature = "contrast") {
            let c = self.contrast();
            let quiet = self.tone(Tone::Quiet, [0xa0a0a0ff, 0x6e6e6eff]);
            let ground = c.map_or(self.pick([0xfdfdfdff, 0x2d2d2dff]), |c| c.button);
            let text = c.map_or(self.canvas_text(), |c| c.button_text);
            let edge = c.map_or(self.pick([0xc8c8c8ff, 0x5a5a5aff]), |c| c.button_text);
            return match disabled {
                true => [ground, quiet, quiet],
                false => [ground, text, edge],
            };
        }
        let (ground, ink) = match (disabled, shown) {
            (true, shown) => shown
                .and_then(Self::contrast)
                .map_or((DISABLED_GROUND, DISABLED_INK), |c| (c.window, c.disabled)),
            (_, Some(palette)) => (palette.canvas(), palette.canvas_text()),
            _ => (GROUND, INK),
        };
        [ground, ink, ink]
    }

    /// The colour of a field's hint. The author may have chosen `pair`.
    pub fn hint(self, pair: Option<[u32; 2]>) -> u32 {
        self.tone(Tone::Quiet, pair.unwrap_or([0x767676ff, 0x9a9a9aff]))
    }

    pub fn pick(self, pair: [u32; 2]) -> u32 {
        pair[usize::from(self.dark)]
    }

    // Scene role indices are one-based. A literal color has no role.
    pub fn role(self, role: exact_scene::ColourRole) -> Option<u32> {
        if let Some(c) = self.contrast() {
            use exact_scene::ColourRole::*;
            return match role {
                Canvas | Field => Some(c.window),
                Link | LinkText => Some(c.link),
                AccentColor | Highlight => Some(c.highlight),
                AccentColorText | HighlightText => Some(c.highlight_text),
                ButtonFace => Some(c.button),
                ButtonText => Some(c.button_text),
                GrayText => Some(c.disabled),
                // A literal colour.
                None => Option::None,
                _ => Some(c.text),
            };
        }
        TerminalCompanion::neutral_role(role, self.dark, self.accent.map(|pair| self.pick(pair)))
    }

    pub fn text_ink(self, scene: &Snapshot, id: u32) -> Option<u32> {
        if let Some(c) = self.contrast() {
            use exact_scene::ColourRole::{Link, LinkText};
            let (row, _) = scene.row::<exact_scene::ColourRoles>(id)?;
            return matches!(row.text, Link | LinkText).then_some(c.link);
        }
        scene
            .row::<exact_scene::ColourRoles>(id)
            .and_then(|(r, _)| self.role(r.text))
            .or_else(|| {
                scene
                    .row::<TextColour>(id)
                    .map(|(r, _)| self.pick([r.light, r.dark]))
            })
    }

    pub fn box_paint(self, scene: &Snapshot, id: u32) -> Option<Paint> {
        Some(self.resolve(scene, id, scene.row::<Paint>(id)?.0))
    }
    pub(super) fn resolve(self, scene: &Snapshot, id: u32, mut p: Paint) -> Paint {
        if let Some(c) = self.contrast() {
            // What the app shows stays shown, in the system's colours.
            let shown = |light: u32, dark: u32, ink| match self.pick([light, dark]) & 255 {
                0 => 0,
                _ => ink,
            };
            p.background_light = shown(p.background_light, p.background_dark, c.window);
            p.top_light = shown(p.top_light, p.top_dark, c.text);
            p.right_light = shown(p.right_light, p.right_dark, c.text);
            p.bottom_light = shown(p.bottom_light, p.bottom_dark, c.text);
            p.left_light = shown(p.left_light, p.left_dark, c.text);
            return p;
        }
        if !self.dark && scene.rows::<exact_scene::ColourRoles>().is_empty() {
            return p;
        }
        let roles = scene
            .row::<exact_scene::ColourRoles>(id)
            .map(|(r, _)| *r)
            .unwrap_or_default();
        let color = |light, dark, role| self.role(role).unwrap_or_else(|| self.pick([light, dark]));
        // The rasterizer and the GTK box both read the light slots of this local copy.
        p.background_light = color(p.background_light, p.background_dark, roles.background);
        p.top_light = color(p.top_light, p.top_dark, roles.top);
        p.right_light = color(p.right_light, p.right_dark, roles.right);
        p.bottom_light = color(p.bottom_light, p.bottom_dark, roles.bottom);
        p.left_light = color(p.left_light, p.left_dark, roles.left);
        p
    }
}
