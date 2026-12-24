//! Session-scoped Android Material You dynamic colour palette and `Table::ColourRoles`
//! resolution (`LLP 1095`, `LLP 1115.001`, `P9`, `P12`).
//!
//! Glass and text share the painted surface and its ancestor invalidations.

#[cfg(exact_dynamic_colours)]
use crate::delta::MASK_TEXT_STYLE;
use crate::delta::{rgba_to_argb, MASK_PAINT};
use crate::Session;
#[cfg(exact_native)]
use exact_scene::ButtonFace;
use exact_scene::{flag, Paint, Revision, Snapshot, Table};
#[cfg(exact_dynamic_colours)]
use exact_scene::{ColourRole, ColourRoles};
#[cfg(all(exact_native, exact_scene_admission, exact_dynamic_colours))]
use exact_scene::{ColourScope, ScopeAccent};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Twelve Material 3 roles required to resolve Exact's semantic colour vocabulary per scheme.
pub const DYNAMIC_ROLE_COUNT: usize = 12;

/// Total `i32` ARGB words transferred across JNI (12 light roles followed by 12 dark roles).
pub const DYNAMIC_PALETTE_WORDS: usize = DYNAMIC_ROLE_COUNT * 2;

/// Material 3 role indices matching `ExactDynamicPalette.kt` (light `0..12`, dark `12..24`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum MaterialRole {
    Primary = 0,
    OnPrimary = 1,
    SecondaryContainer = 2,
    Surface = 3,
    OnSurface = 4,
    OnSurfaceVariant = 5,
    SurfaceContainerLow = 6,
    SurfaceContainer = 7,
    SurfaceContainerHigh = 8,
    SurfaceContainerHighest = 9,
    OutlineVariant = 10,
    Error = 11,
}

#[inline]
#[cfg(exact_dynamic_colours)]
pub(crate) const fn argb_to_rgba(argb: u32) -> u32 {
    (argb << 8) | (argb >> 24)
}

/// Session-owned dynamic colour state (`P12`: zero process-global state).
#[derive(Default)]
pub(crate) struct DynamicColourState {
    #[cfg(exact_dynamic_colours)]
    pub palette: Option<DynamicPalette>,
    /// Each glass or accent text node maps to its ancestors. The reverse index
    /// limits paint invalidations to nodes that use the changed surface.
    pub accent_text_nodes: BTreeMap<u32, Vec<u32>>,
    pub accent_ancestors: HashMap<u32, HashSet<u32>>,
}

impl DynamicColourState {
    pub(crate) fn clear_accent_text(&mut self) {
        self.accent_text_nodes.clear();
        self.accent_ancestors.clear();
    }

    pub(crate) fn remove_accent_text(&mut self, tid: u32) {
        if let Some(old_chain) = self.accent_text_nodes.remove(&tid) {
            for anc in old_chain {
                if let Some(set) = self.accent_ancestors.get_mut(&anc) {
                    set.remove(&tid);
                    if set.is_empty() {
                        self.accent_ancestors.remove(&anc);
                    }
                }
            }
        }
    }

    pub(crate) fn set_accent_text(&mut self, tid: u32, chain: Vec<u32>) {
        self.remove_accent_text(tid);
        for &anc in &chain {
            self.accent_ancestors.entry(anc).or_default().insert(tid);
        }
        self.accent_text_nodes.insert(tid, chain);
    }
}

#[cfg(exact_dynamic_colours)]
impl Session {
    /// Update this session's Android Material You dynamic palette (24 ARGB `i32` words: 12 light,
    /// 12 dark). Fails closed on wrong length (`P13`); identical updates are a no-op (`P1`).
    pub fn set_dynamic_palette(&mut self, words: &[i32]) -> Result<bool, &'static str> {
        let next = DynamicPalette::from_words(words)
            .ok_or("dynamic-palette.length: expected 24 ARGB role words")?;
        if self.dynamic_colours.palette == Some(next) {
            return Ok(false);
        }
        self.dynamic_colours.palette = Some(next);
        if !self.roots.is_empty() {
            self.pending_theme_refresh = true;
        }
        Ok(true)
    }
}

/// Session-owned Material 3 dynamic palette (`P12`: zero process-global state).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DynamicPalette {
    light: [u32; DYNAMIC_ROLE_COUNT],
    dark: [u32; DYNAMIC_ROLE_COUNT],
}

impl DynamicPalette {
    /// Parse 24 ARGB `i32` words (12 light followed by 12 dark). Returns `None` on length mismatch.
    pub fn from_words(words: &[i32]) -> Option<Self> {
        if words.len() != DYNAMIC_PALETTE_WORDS {
            return None;
        }
        let mut light = [0u32; DYNAMIC_ROLE_COUNT];
        let mut dark = [0u32; DYNAMIC_ROLE_COUNT];
        for i in 0..DYNAMIC_ROLE_COUNT {
            light[i] = words[i] as u32;
            dark[i] = words[DYNAMIC_ROLE_COUNT + i] as u32;
        }
        Some(Self { light, dark })
    }

    #[inline]
    pub const fn role(&self, role: MaterialRole, dark: bool) -> u32 {
        let table = if dark { &self.dark } else { &self.light };
        table[role as usize]
    }
}

/// Mutable RGBA paint channels updated in place by [`apply_paint_roles`].
#[cfg(exact_dynamic_colours)]
pub(crate) struct PaintChannels {
    pub bg: u32,
    pub borders: [u32; 4],
}

#[inline]
#[cfg(exact_dynamic_colours)]
fn scale_argb_alpha(argb: u32, percent: u32) -> u32 {
    let a = (argb >> 24) & 0xFF;
    let scaled = ((a * percent + 50) / 100).min(255);
    (scaled << 24) | (argb & 0x00FF_FFFF)
}

/// Composite a possibly translucent `fg_argb` over an opaque `bg_argb` (sRGB source-over).
fn composite_over_opaque(fg_argb: u32, bg_argb: u32) -> u32 {
    let a = (fg_argb >> 24) & 0xFF;
    if a == 255 {
        return fg_argb;
    }
    let inv = 255 - a;
    let blend = |shift: u32| -> u32 {
        let f = (fg_argb >> shift) & 0xFF;
        let b = (bg_argb >> shift) & 0xFF;
        (f * a + b * inv + 127) / 255
    };
    0xFF00_0000 | (blend(16) << 16) | (blend(8) << 8) | blend(0)
}

/// WCAG 2.1 relative luminance for an opaque ARGB colour.
#[cfg(exact_dynamic_colours)]
fn relative_luminance_argb(argb: u32) -> f32 {
    let linear = |v: u8| {
        let c = v as f32 / 255.0;
        if c <= 0.040_45 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let r = ((argb >> 16) & 0xFF) as u8;
    let g = ((argb >> 8) & 0xFF) as u8;
    let b = (argb & 0xFF) as u8;
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

/// Choose high-contrast foreground ink (`#FF000000` or `#FFFFFFFF`) for an already-composited
/// opaque effective surface ARGB colour.
#[cfg(exact_dynamic_colours)]
fn contrast_ink_on_surface(effective_opaque_argb: u32) -> u32 {
    // Equal-contrast threshold against black and white: sqrt(1.05 * 0.05) - 0.05.
    if relative_luminance_argb(effective_opaque_argb) > 0.179_128_78 {
        0xFF00_0000
    } else {
        0xFFFF_FFFF
    }
}

/// Map an Exact `ColourRole` to its Material 3 role and alpha percentage (`LLP 1115.001`).
/// Non-red/non-blue system hues return `None` and fall back to `exact_schema::COLOR_ROLES`.
#[cfg(exact_dynamic_colours)]
pub(crate) const fn material_mapping(role: ColourRole) -> Option<(MaterialRole, u32)> {
    use ColourRole as R;
    use MaterialRole as M;
    match role {
        R::Canvas | R::Background => Some((M::Surface, 100)),
        R::CanvasText | R::Label | R::FieldText | R::HighlightText => Some((M::OnSurface, 100)),
        R::SecondaryLabel | R::Placeholder => Some((M::OnSurfaceVariant, 100)),
        R::TertiaryLabel | R::GrayText => Some((M::OnSurface, 38)),
        R::QuaternaryLabel => Some((M::OnSurface, 12)),
        R::Separator | R::OpaqueSeparator => Some((M::OutlineVariant, 100)),
        R::AccentColor | R::LinkText | R::Link | R::ButtonText | R::SystemBlue | R::Symbol => {
            Some((M::Primary, 100))
        }
        R::AccentColorText => Some((M::OnPrimary, 100)),
        R::Field | R::Fill | R::SecondaryFill | R::TertiaryFill | R::QuaternaryFill => {
            Some((M::SurfaceContainerHighest, 100))
        }
        R::ButtonFace => Some((M::SecondaryContainer, 100)),
        R::SecondaryBackground | R::GroupedBackground => Some((M::SurfaceContainerLow, 100)),
        R::SecondaryGroupedBackground | R::TertiaryBackground => Some((M::SurfaceContainer, 100)),
        R::TertiaryGroupedBackground => Some((M::SurfaceContainerHigh, 100)),
        R::Highlight => Some((M::Primary, 40)),
        R::SystemRed => Some((M::Error, 100)),
        _ => None,
    }
}

/// Whether `role` tracks the nearest enclosing `accent-color` scope override.
#[inline]
#[cfg(exact_dynamic_colours)]
pub(crate) const fn role_follows_accent(role: ColourRole) -> bool {
    matches!(
        role,
        ColourRole::AccentColor
            | ColourRole::AccentColorText
            | ColourRole::LinkText
            | ColourRole::Link
            | ColourRole::ButtonText
            | ColourRole::Highlight
            | ColourRole::Symbol
    )
}

/// Whether any active slot in `roles` tracks `accent-color` scope overrides (`P1` invalidation).
#[cfg(exact_dynamic_colours)]
pub(crate) fn row_follows_accent(roles: &ColourRoles) -> bool {
    roles.roles().any(|(_, role)| role_follows_accent(role))
}

// Native faces use the same scope, palette and backdrop tracking as authored roles.
#[cfg(exact_dynamic_colours)]
fn paint_roles(snap: &Snapshot, id: u32) -> Option<ColourRoles> {
    let authored = snap.row::<ColourRoles>(id).map(|(r, _)| *r);
    #[cfg(exact_native)]
    {
        use ColourRole as R;
        let mut roles = authored.unwrap_or_default();
        let node = &snap.item(id)?.node;
        if node.kind == exact_scene::Kind::Progress as u32 {
            roles.tint = R::AccentColor;
        } else if node.kind == exact_scene::Kind::Button as u32 {
            let Some((face, _)) = snap.row::<ButtonFace>(id) else {
                return authored;
            };
            let disabled = node.flags & flag::DISABLED != 0
                && !snap
                    .row::<exact_scene::Effect>(id)
                    .is_some_and(|(ef, _)| ef.disabled_styled != 0);
            let (bg, ink) = match face.style {
                2..=4 | 7..=8 if disabled => (R::QuaternaryLabel, R::CanvasText),
                2 => (R::ButtonFace, R::CanvasText),
                3 | 7 => (R::Highlight, R::AccentColor),
                4 | 8 => (R::AccentColor, R::AccentColorText),
                6 => {
                    let (edge, ink) = if disabled {
                        (R::QuaternaryLabel, R::CanvasText)
                    } else {
                        (R::Separator, R::AccentColor)
                    };
                    for side in [
                        &mut roles.top,
                        &mut roles.right,
                        &mut roles.bottom,
                        &mut roles.left,
                    ] {
                        if *side == R::None {
                            *side = edge;
                        }
                    }
                    (R::None, ink)
                }
                _ => return authored,
            };
            if roles.background == R::None {
                roles.background = bg;
            }
            if roles.text == R::None && snap.row::<exact_scene::TextColour>(id).is_none() {
                roles.text = ink;
            }
        } else {
            return authored;
        }
        return Some(roles);
    }
    #[cfg(not(exact_native))]
    authored
}

#[cfg(exact_dynamic_colours)]
fn uses_role(snap: &Snapshot, id: u32, matches: fn(ColourRole) -> bool) -> bool {
    #[cfg(exact_canvas_images)]
    if snap
        .row::<exact_scene::ImageStyle>(id)
        .and_then(|(s, _)| ColourRole::of(s.symbol_ink))
        .is_some_and(matches)
    {
        return true;
    }
    paint_roles(snap, id).is_some_and(|r| r.roles().any(|(_, role)| matches(role)))
}

#[cfg(all(exact_native, exact_scene_admission, exact_dynamic_colours))]
pub(crate) fn node_follows_accent(snap: &Snapshot, id: u32) -> bool {
    uses_role(snap, id, role_follows_accent)
}

fn surface_mask(snap: &Snapshot, id: u32) -> u8 {
    #[cfg(exact_dynamic_colours)]
    if uses_role(snap, id, |r| r == ColourRole::AccentColorText) {
        return MASK_PAINT | MASK_TEXT_STYLE;
    }
    #[cfg(exact_native)]
    if crate::material::BACKDROPS
        && snap.row::<exact_scene::Material>(id).is_some_and(|(m, _)| {
            let translucent = |tint: u32| (1..255).contains(&(tint & 255));
            m.tinted != 0 && (translucent(m.tint_light) || translucent(m.tint_dark))
        })
    {
        return MASK_PAINT;
    }
    0
}

fn ancestor_chain(snap: &Snapshot, start: Option<u32>) -> Vec<u32> {
    std::iter::successors(start, |&id| snap.parent(id))
        .take(crate::MAX_SCENE_DEPTH)
        .collect()
}

/// Record `id` and its ancestor chain in `state` for both contrast and the solid glass fallback.
pub(crate) fn update_surface_chain(snap: &Snapshot, id: u32, state: &mut DynamicColourState) {
    if surface_mask(snap, id) != 0 {
        state.set_accent_text(id, ancestor_chain(snap, Some(id)));
    } else if !state.accent_text_nodes.is_empty() {
        state.remove_accent_text(id);
    }
}

/// Collect colour invalidations for text and glass whose ancestor backdrop
/// (`Paint`, `ColourRoles`, `Material`, `ColourScope`) or ancestor chain changed in `rev`
/// (`P1`: O(|changed| + |affected|) via `state.accent_ancestors`, zero full-set scan).
pub(crate) fn collect_role_invalidations(
    snap: &Snapshot,
    rev: &Revision,
    scope_changed: impl IntoIterator<Item = u32>,
    reparented_roots: &[u32],
    state: &mut DynamicColourState,
) -> Vec<(u32, u8)> {
    let mut out = Vec::new();
    let mut paint_changed: HashSet<u32> = HashSet::new();
    for r in &rev.removals {
        let id = r.key as u32;
        match Table::of(r.table) {
            Some(Table::Node) => state.remove_accent_text(id),
            #[cfg(all(exact_dynamic_colours, exact_canvas_images))]
            Some(Table::ImageStyle) => update_surface_chain(snap, id, state),
            #[cfg(all(exact_native, exact_dynamic_colours))]
            Some(Table::TextColour) if snap.row::<ButtonFace>(id).is_some() => {
                update_surface_chain(snap, id, state);
            }
            Some(Table::Paint) => {
                paint_changed.insert(id);
            }
            Some(Table::ColourRoles | Table::Material | Table::ButtonFace) => {
                paint_changed.insert(id);
                update_surface_chain(snap, id, state);
            }
            _ => {}
        }
    }
    #[cfg(exact_dynamic_colours)]
    for row in &rev.colour_roles {
        out.push((row.node, MASK_PAINT | MASK_TEXT_STYLE));
        paint_changed.insert(row.node);
        update_surface_chain(snap, row.node, state);
    }
    #[cfg(all(exact_dynamic_colours, exact_canvas_images))]
    for row in &rev.imagery {
        update_surface_chain(snap, row.node, state);
    }
    #[cfg(exact_native)]
    for row in &rev.materials {
        if crate::material::BACKDROPS {
            update_surface_chain(snap, row.node, state);
        }
        paint_changed.insert(row.node);
    }
    #[cfg(all(exact_native, exact_dynamic_colours))]
    {
        for row in &rev.colours {
            if snap.row::<ButtonFace>(row.node).is_some() {
                update_surface_chain(snap, row.node, state);
            }
        }
        for row in &rev.button_faces {
            update_surface_chain(snap, row.node, state);
        }
        for row in &rev.nodes {
            if row.kind == exact_scene::Kind::Button as u32
                && snap.row::<ButtonFace>(row.node).is_some()
            {
                paint_changed.insert(row.node);
                update_surface_chain(snap, row.node, state);
            }
        }
    }
    if state.accent_text_nodes.is_empty() {
        return out;
    }
    paint_changed.extend(rev.paints.iter().map(|row| row.node));
    #[cfg(exact_native)]
    paint_changed.extend(rev.button_faces.iter().map(|row| row.node));
    paint_changed.extend(scope_changed);
    paint_changed.extend(reparented_roots);
    let affected: HashSet<u32> = paint_changed
        .iter()
        .filter_map(|id| state.accent_ancestors.get(id))
        .flatten()
        .copied()
        .collect();
    for id in affected {
        if !reparented_roots.is_empty() {
            state.set_accent_text(id, ancestor_chain(snap, Some(id)));
        }
        out.push((id, surface_mask(snap, id)));
    }
    out
}

/// Resolve the nearest enclosing authored `accent-color` ARGB override (`None` on `auto`/absent).
#[cfg(exact_dynamic_colours)]
pub(crate) fn effective_accent_argb(snap: &Snapshot, node: u32, dark: bool) -> Option<u32> {
    #[cfg(all(exact_native, exact_scene_admission))]
    {
        let mut cur = Some(node);
        for _ in 0..crate::MAX_SCENE_DEPTH {
            let Some(id) = cur else { break };
            if let Some((scope, _)) = snap.row::<ColourScope>(id) {
                if scope.accent == ScopeAccent::Rgba as u32 {
                    let rgba = if dark { scope.dark } else { scope.light };
                    return Some(rgba_to_argb(rgba));
                }
                if scope.accent == ScopeAccent::Auto as u32 {
                    return None;
                }
            }
            cur = snap.parent(id);
        }
        None
    }
    #[cfg(not(all(exact_native, exact_scene_admission)))]
    {
        let _ = (snap, node, dark);
        None
    }
}

#[cfg(exact_dynamic_colours)]
fn neutral_role_argb(role: ColourRole, dark: bool) -> Option<u32> {
    let idx = (role as u32).checked_sub(1)?;
    let entry = exact_schema::metrics::role_of(u8::try_from(idx).ok()?)?;
    Some(rgba_to_argb(if dark {
        entry.neutral_dark
    } else {
        entry.neutral_light
    }))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AccentTextSurface {
    #[cfg(exact_dynamic_colours)]
    PlatformOnPrimary,
    ContrastOver(u32),
    Unbacked,
}

#[derive(Clone, Copy)]
enum AccentFill {
    None,
    #[cfg(exact_dynamic_colours)]
    Platform {
        dark: bool,
    },
    Composited,
}

impl AccentFill {
    fn ink(self, _dark: bool, surface: u32, accent: Option<u32>) -> AccentTextSurface {
        match self {
            Self::None => accent.map_or(AccentTextSurface::Unbacked, |a| {
                AccentTextSurface::ContrastOver(composite_over_opaque(a, surface))
            }),
            #[cfg(exact_dynamic_colours)]
            Self::Platform { dark: scheme } if scheme == _dark => {
                AccentTextSurface::PlatformOnPrimary
            }
            _ => AccentTextSurface::ContrastOver(surface),
        }
    }
}

/// Resolve the effective opaque painted surface behind `AccentColorText` at `node`.
///
/// Walks `Paint`, `ColourRoles.background`, `Material`, and field and picker fallback backgrounds
/// top-down in paint order over the window's host surface (`host_dark`), matching `delta.rs`'s
/// encoded background precedence 1-for-1 (including nested `AccentColorText` backgrounds,
/// cross-scheme transitions, and Glass/field fallbacks over transparent fills). When
/// `include_self` is false (resolving `node`'s own `background-color="AccentColorText"`), stops
/// at `node`'s parent. Unobstructed same-scheme platform `AccentColor` fills return
/// `AccentTextSurface::PlatformOnPrimary` so Material You `OnPrimary` is preserved even if an
/// unpainted inner descendant overrides `accent-color`.
fn resolve_surface(
    snap: &Snapshot,
    node: u32,
    self_accent: Option<u32>,
    dark: bool,
    host_dark: bool,
    palette: Option<&DynamicPalette>,
    include_self: bool,
) -> (AccentTextSurface, u32) {
    let start = if include_self {
        Some(node)
    } else {
        snap.parent(node)
    };
    let chain = ancestor_chain(snap, start);
    // Match the window colour in ExactDynamicPaletteStub.
    #[cfg(not(exact_dynamic_colours))]
    let mut surface = if host_dark { 0xFF0F_172A } else { 0xFFF8_FAFC };
    #[cfg(exact_dynamic_colours)]
    let mut surface = palette
        .map(|pal| pal.role(MaterialRole::Surface, host_dark))
        .or_else(|| neutral_role_argb(ColourRole::Canvas, host_dark))
        .unwrap_or(if host_dark { 0xFF00_0000 } else { 0xFFFF_FFFF });
    let mut fill = AccentFill::None;
    for &id in chain.iter().rev() {
        #[cfg(exact_native)]
        let id_dark = crate::material::effective_dark(snap, id, host_dark, false);
        #[cfg(not(exact_native))]
        let id_dark = host_dark;
        #[cfg(exact_dynamic_colours)]
        let (resolved, accent_fill) = {
            let role = paint_roles(snap, id).map_or(ColourRole::None, |r| r.background);
            let accent = role_follows_accent(role)
                .then(|| effective_accent_argb(snap, id, id_dark))
                .flatten();
            let behind = if role == ColourRole::AccentColorText {
                fill.ink(id_dark, surface, accent)
            } else {
                AccentTextSurface::Unbacked
            };
            let color = resolve_role_argb(role, id_dark, palette, accent, behind);
            let next = match role {
                ColourRole::AccentColor
                    if accent.is_none() && color.is_some_and(|c| c >> 24 == 255) =>
                {
                    Some(AccentFill::Platform { dark: id_dark })
                }
                ColourRole::AccentColor | ColourRole::AccentColorText => {
                    Some(AccentFill::Composited)
                }
                _ => None,
            };
            (color, next)
        };
        #[cfg(not(exact_dynamic_colours))]
        let (resolved, accent_fill) = (None, None);
        let mut bg_argb = resolved.unwrap_or_else(|| {
            snap.row::<Paint>(id).map_or(0, |(p, _)| {
                rgba_to_argb(if id_dark {
                    p.background_dark
                } else {
                    p.background_light
                })
            })
        });
        #[cfg(exact_native)]
        if (bg_argb >> 24) == 0 {
            let face = snap.row::<ButtonFace>(id).map(|(face, _)| face);
            let (rgba, _) = crate::material::fallback_fill(snap, id, id_dark, face);
            if rgba != 0 {
                bg_argb = rgba_to_argb(rgba);
            }
        }
        if (bg_argb >> 24) == 0
            && snap.item(id).is_some_and(|i| {
                crate::fields::field_surface(i.node.kind) && i.node.flags & flag::FIELDBARE == 0
            })
        {
            bg_argb = palette
                .map(|pal| pal.role(MaterialRole::SurfaceContainerHighest, id_dark))
                .unwrap_or(if id_dark { 0xFF1E_293B } else { 0xFFF1_F5F9 });
        }
        if bg_argb >> 24 != 0 {
            surface = composite_over_opaque(bg_argb, surface);
            if !matches!(fill, AccentFill::None) {
                fill = AccentFill::Composited;
            }
        }
        fill = accent_fill.unwrap_or(fill);
    }
    (fill.ink(dark, surface, self_accent), surface)
}

#[cfg(exact_native)]
impl Session {
    pub(crate) fn glass_surface(&self, node: u32, dark: bool, host_dark: bool) -> u32 {
        #[cfg(exact_dynamic_colours)]
        let palette = self.dynamic_colours.palette.as_ref();
        #[cfg(not(exact_dynamic_colours))]
        let palette = None;
        resolve_surface(&self.snapshot, node, None, dark, host_dark, palette, true).1
    }
}

#[cfg(exact_dynamic_colours)]
fn resolve_role_argb(
    role: ColourRole,
    dark: bool,
    palette: Option<&DynamicPalette>,
    accent_argb: Option<u32>,
    effective_surface: AccentTextSurface,
) -> Option<u32> {
    if role == ColourRole::None {
        return None;
    }
    if role == ColourRole::AccentColorText {
        match effective_surface {
            AccentTextSurface::ContrastOver(effective) => {
                return Some(contrast_ink_on_surface(effective));
            }
            AccentTextSurface::PlatformOnPrimary => {
                return palette
                    .map(|pal| pal.role(MaterialRole::OnPrimary, dark))
                    .or_else(|| neutral_role_argb(ColourRole::AccentColorText, dark));
            }
            AccentTextSurface::Unbacked => {}
        }
    }
    #[cfg(all(exact_native, exact_scene_admission))]
    if let Some(accent) = accent_argb.filter(|_| role_follows_accent(role)) {
        return Some(match role {
            ColourRole::Highlight => scale_argb_alpha(accent, 40),
            ColourRole::AccentColorText => {
                let base = palette
                    .map(|pal| pal.role(MaterialRole::Surface, dark))
                    .or_else(|| neutral_role_argb(ColourRole::Canvas, dark))
                    .unwrap_or(if dark { 0xFF00_0000 } else { 0xFFFF_FFFF });
                contrast_ink_on_surface(composite_over_opaque(accent, base))
            }
            _ => accent,
        });
    }
    #[cfg(not(all(exact_native, exact_scene_admission)))]
    let _ = accent_argb;
    if let Some(pal) = palette {
        if let Some((mrole, pct)) = material_mapping(role) {
            let base = pal.role(mrole, dark);
            return Some(if pct == 100 {
                base
            } else {
                scale_argb_alpha(base, pct)
            });
        }
    }
    neutral_role_argb(role, dark)
}

/// Apply `Table::ColourRoles` background and physical border roles onto RGBA `MASK_PAINT` fields.
#[cfg(exact_dynamic_colours)]
pub(crate) fn apply_paint_roles(
    snap: &Snapshot,
    node: u32,
    dark: bool,
    host_dark: bool,
    palette: Option<&DynamicPalette>,
    channels: &mut PaintChannels,
) {
    let Some(roles) = paint_roles(snap, node) else {
        return;
    };
    let accent = if row_follows_accent(&roles) {
        effective_accent_argb(snap, node, dark)
    } else {
        None
    };
    let bg_surface = if roles.background == ColourRole::AccentColorText {
        resolve_surface(snap, node, accent, dark, host_dark, palette, false).0
    } else {
        AccentTextSurface::Unbacked
    };
    let side_roles = [roles.top, roles.right, roles.bottom, roles.left];
    let border_surface = if side_roles.contains(&ColourRole::AccentColorText) {
        resolve_surface(snap, node, accent, dark, host_dark, palette, true).0
    } else {
        AccentTextSurface::Unbacked
    };
    if let Some(c) = resolve_role_argb(roles.background, dark, palette, accent, bg_surface) {
        channels.bg = argb_to_rgba(c);
    }
    for (idx, role) in side_roles.into_iter().enumerate() {
        if let Some(c) = resolve_role_argb(role, dark, palette, accent, border_surface) {
            let mut rgba = argb_to_rgba(c);
            if (roles.inset & (1 << idx)) != 0 {
                rgba = exact_core_engine::inset_rgba(rgba, idx == 0 || idx == 3);
            }
            channels.borders[idx] = rgba;
        }
    }
}

/// Apply `Table::ColourRoles` and `ImageStyle.symbol_ink` onto ARGB `MASK_TEXT_STYLE`.
#[cfg(exact_dynamic_colours)]
pub(crate) fn apply_text_roles(
    snap: &Snapshot,
    node: u32,
    dark: bool,
    host_dark: bool,
    palette: Option<&DynamicPalette>,
    is_symbol: bool,
    text_color_argb: &mut Option<u32>,
) {
    // Native button caption symbols publish explicit `-exact-tint-color` through `ImageStyle`
    // (`symbol_ink` for semantic roles, `tint` for literals), taking precedence over inherited
    // `ColourRoles.symbol_tint` (`engine/core-engine/src/publication.rs`).
    #[cfg(exact_canvas_images)]
    let (image_symbol_role, has_literal_tint) = if is_symbol {
        snap.row::<exact_scene::ImageStyle>(node)
            .map_or((ColourRole::None, false), |(s, _)| {
                (
                    if s.symbol_ink != 0 {
                        ColourRole::of(s.symbol_ink).unwrap_or(ColourRole::None)
                    } else {
                        ColourRole::None
                    },
                    s.tint != 0,
                )
            })
    } else {
        (ColourRole::None, false)
    };
    #[cfg(not(exact_canvas_images))]
    let (image_symbol_role, has_literal_tint) = (ColourRole::None, false);
    if is_symbol && image_symbol_role == ColourRole::None && has_literal_tint {
        return;
    }
    let active_role = if is_symbol {
        if image_symbol_role != ColourRole::None {
            image_symbol_role
        } else {
            snap.row::<ColourRoles>(node)
                .map_or(ColourRole::None, |(r, _)| r.symbol_tint)
        }
    } else if let Some(roles) = paint_roles(snap, node) {
        if roles.tint != ColourRole::None {
            roles.tint
        } else {
            roles.text
        }
    } else {
        ColourRole::None
    };
    if active_role == ColourRole::None {
        return;
    }
    let accent = if role_follows_accent(active_role) {
        effective_accent_argb(snap, node, dark)
    } else {
        None
    };
    let effective_surface = if active_role == ColourRole::AccentColorText {
        resolve_surface(snap, node, accent, dark, host_dark, palette, true).0
    } else {
        AccentTextSurface::Unbacked
    };
    if let Some(c) = resolve_role_argb(active_role, dark, palette, accent, effective_surface) {
        *text_color_argb = Some(c);
    }
}
