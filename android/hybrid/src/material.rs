//! Android control and surface paint (LLP 1172.001, LLP 1053.000, LLP 1069.011).

#[cfg(exact_native)]
use exact_scene::{flag, ButtonFace, Effect, Material, Node, Paint, Snapshot};
#[cfg(all(exact_native, exact_scene_admission))]
use exact_scene::{ColourScope, Revision, ScopeAccent, ScopeScheme, Table};
#[cfg(all(exact_native, exact_scene_admission))]
use std::collections::{BTreeSet, HashMap};

/// Cached non-inherit `Table::ColourScope` state per node: `(scheme, accent, light, dark)`.
#[cfg(exact_scene_admission)]
pub(crate) type ScopeKey = (u32, u32, u32, u32);

/// Nodes invalidated by `Table::ColourScope` updates across one revision.
#[cfg(exact_scene_admission)]
pub(crate) struct ScopeInvalidations {
    pub scheme: Vec<u32>,
    pub accent: Vec<u32>,
}

/// Snapshot one node's non-inherit `ColourScope` entry during a whole-delta walk.
#[cfg(exact_scene_admission)]
pub(crate) fn record_whole_scope(
    snapshot: &Snapshot,
    id: u32,
    sent_scopes: &mut HashMap<u32, ScopeKey>,
) {
    if let Some((scope, _)) = snapshot.row::<ColourScope>(id) {
        let is_inherit = scope.scheme == ScopeScheme::Inherit as u32
            && scope.accent == ScopeAccent::Inherit as u32;
        if !is_inherit {
            sent_scopes.insert(id, (scope.scheme, scope.accent, scope.light, scope.dark));
        }
    }
}

/// Resolve a node's effective colour scheme (`true` = dark, `false` = light) from the nearest
/// enclosing `Table::ColourScope` row, falling back to `host_dark` when no ancestor overrides it.
pub(crate) fn effective_dark(
    snap: &exact_scene::Snapshot,
    node: u32,
    host_dark: bool,
    seed_ignore: bool,
) -> bool {
    #[cfg(exact_scene_admission)]
    if !seed_ignore {
        for id in
            std::iter::successors(Some(node), |&id| snap.parent(id)).take(crate::MAX_SCENE_DEPTH)
        {
            if let Some((scope, _)) = snap.row::<ColourScope>(id) {
                if scope.scheme == ScopeScheme::Dark as u32 {
                    return true;
                }
                if scope.scheme == ScopeScheme::Light as u32 {
                    return false;
                }
            }
        }
    }
    #[cfg(not(exact_scene_admission))]
    let _ = (snap, node, seed_ignore);
    host_dark
}

/// Collect descendants whose effective colour scheme or `accent-color` changed across `rev` or
/// due to reparenting existing same-generation subtrees (`reparented_roots`), updating
/// `sent_scopes` once. Stops at unchanged nested overrides (`P1`).
#[cfg(exact_scene_admission)]
pub(crate) fn collect_scope_invalidations(
    snapshot: &Snapshot,
    rev: &Revision,
    reparented_roots: &[u32],
    sent_scopes: &mut HashMap<u32, ScopeKey>,
) -> ScopeInvalidations {
    let inherit_key: ScopeKey = (
        ScopeScheme::Inherit as u32,
        ScopeAccent::Inherit as u32,
        0,
        0,
    );
    let mut scheme_roots: Vec<u32> = Vec::new();
    let mut accent_roots: Vec<u32> = Vec::new();
    for &id in reparented_roots {
        let scope = snapshot.row::<ColourScope>(id).map(|(s, _)| s);
        if scope.is_none_or(|s| s.scheme == ScopeScheme::Inherit as u32) {
            scheme_roots.push(id);
        }
        if scope.is_none_or(|s| s.accent == ScopeAccent::Inherit as u32) {
            accent_roots.push(id);
        }
    }
    for r in &rev.removals {
        let id = r.key as u32;
        // Replacing a node also clears its old side rows without a scope removal.
        let node_removed = r.table == Table::Node as u32;
        if node_removed {
            if snapshot.row::<ColourScope>(id).is_some() {
                continue;
            }
        } else if r.table != Table::ColourScope as u32 {
            continue;
        }
        let Some(prev) = sent_scopes.remove(&id) else {
            continue;
        };
        if node_removed && snapshot.item(id).is_none() {
            continue;
        }
        if prev.0 != ScopeScheme::Inherit as u32 {
            scheme_roots.push(id);
        }
        if prev.1 != ScopeAccent::Inherit as u32 {
            accent_roots.push(id);
        }
    }
    for row in &rev.scopes {
        let next: ScopeKey = (row.scheme, row.accent, row.light, row.dark);
        let prev = sent_scopes.get(&row.node).copied().unwrap_or(inherit_key);
        if next.0 == ScopeScheme::Inherit as u32 && next.1 == ScopeAccent::Inherit as u32 {
            sent_scopes.remove(&row.node);
        } else {
            sent_scopes.insert(row.node, next);
        }
        if next.0 != prev.0 {
            scheme_roots.push(row.node);
        }
        if (next.1, next.2, next.3) != (prev.1, prev.2, prev.3) {
            accent_roots.push(row.node);
        }
    }
    let walk = |mut roots: Vec<u32>,
                stops_at: fn(&ColourScope) -> bool,
                include: fn(&Snapshot, u32) -> bool|
     -> Vec<u32> {
        if roots.is_empty() {
            return Vec::new();
        }
        let root_set: BTreeSet<u32> = roots.iter().copied().collect();
        let mut visited: BTreeSet<u32> = BTreeSet::new();
        let mut out: Vec<u32> = Vec::new();
        while let Some(cur) = roots.pop() {
            if !root_set.contains(&cur)
                && snapshot
                    .row::<ColourScope>(cur)
                    .is_some_and(|(s, _)| stops_at(s))
            {
                continue;
            }
            if !visited.insert(cur) {
                continue;
            }
            let Some(item) = snapshot.item(cur) else {
                continue;
            };
            if include(snapshot, cur) {
                out.push(cur);
            }
            roots.extend_from_slice(&item.children);
        }
        out
    };
    let scheme = walk(
        scheme_roots,
        |s| s.scheme != ScopeScheme::Inherit as u32,
        |_, _| true,
    );
    let accent_predicate = |snap: &Snapshot, id: u32| -> bool {
        if snap
            .row::<ButtonFace>(id)
            .is_some_and(|(f, _)| is_prominent_button_style(f.style))
        {
            return true;
        }
        #[cfg(exact_dynamic_colours)]
        if crate::dynamic_colours::node_follows_accent(snap, id) {
            return true;
        }
        false
    };
    let accent = walk(
        accent_roots,
        |s| s.accent != ScopeAccent::Inherit as u32,
        accent_predicate,
    );
    ScopeInvalidations { scheme, accent }
}

/// Compute the RGBA fallback background fill for a `Table::Material` row (`None` when the row
/// carries no active `backgroundMaterial`).
#[cfg(exact_native)]
pub(crate) fn material_background_rgba(mat: &Material, dark: bool) -> Option<u32> {
    if mat.material == 0 {
        return None;
    }
    if mat.tinted != 0 {
        let c = if dark { mat.tint_dark } else { mat.tint_light };
        if (c & 0xFF) != 0 {
            return Some(c);
        }
    }
    let surface = if dark { 0x2626_29B3 } else { 0xFFFF_FFB3 };
    Some(
        exact_core_plan::vocab::MATERIALS
            .get((mat.material - 1) as usize)
            .and_then(|name| exact_core_plan::vocab::material(name))
            .map(|m| {
                let c = if dark { m.dark } else { m.light };
                u32::from_be_bytes(c)
            })
            .unwrap_or(surface),
    )
}

/// Whether `style` is a prominent/filled button face (`filled`, `bordered-prominent`,
/// `prominent-glass`, `prominent-clear-glass`).
#[cfg(exact_native)]
#[inline]
pub(crate) fn is_prominent_button_style(style: u32) -> bool {
    matches!(style, 4 | 8 | 10 | 12)
}

#[cfg(exact_native)]
fn effective_accent_rgba(snapshot: &Snapshot, node: u32, dark: bool) -> Option<u32> {
    #[cfg(exact_scene_admission)]
    {
        for id in std::iter::successors(Some(node), |&id| snapshot.parent(id))
            .take(crate::MAX_SCENE_DEPTH)
        {
            if let Some((scope, _)) = snapshot.row::<ColourScope>(id) {
                if scope.accent == ScopeAccent::Rgba as u32 {
                    return Some(if dark { scope.dark } else { scope.light });
                }
                if scope.accent == ScopeAccent::Auto as u32 {
                    return None;
                }
            }
        }
        None
    }
    #[cfg(not(exact_scene_admission))]
    {
        let _ = (snapshot, node, dark);
        None
    }
}

#[cfg(exact_native)]
fn is_disabled_default_button(snapshot: &Snapshot, id: u32, node_flags: u32) -> bool {
    (node_flags & flag::DISABLED) != 0
        && snapshot
            .row::<Effect>(id)
            .is_none_or(|(ef, _)| ef.disabled_styled == 0)
}

#[cfg(exact_native)]
fn relative_luminance_rgba(rgba: u32) -> f32 {
    let linear = |v: u8| {
        let c = v as f32 / 255.0;
        if c <= 0.040_45 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let r = ((rgba >> 24) & 0xFF) as u8;
    let g = ((rgba >> 16) & 0xFF) as u8;
    let b = ((rgba >> 8) & 0xFF) as u8;
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

/// Compute the RGBA fallback background fill for a native `Table::ButtonFace` row,
/// taking enclosing `ColourScope` accent overrides and disabled state into account.
#[cfg(exact_native)]
pub(crate) fn button_face_background_rgba(
    snapshot: &Snapshot,
    id: u32,
    node_flags: u32,
    face: &ButtonFace,
    dark: bool,
) -> Option<u32> {
    if !matches!(face.style, 4 | 8 | 9..=12) {
        return None;
    }
    if is_prominent_button_style(face.style) && is_disabled_default_button(snapshot, id, node_flags)
    {
        // Material 3 filled button disabled container: 12% onSurface.
        return Some(if dark { 0xE6E1_E51F } else { 0x1C1B_1F1F });
    }
    if (face.flags & (1 << 6)) != 0 {
        let c = if dark {
            face.tint_dark
        } else {
            face.tint_light
        };
        if (c & 0xFF) != 0 {
            return Some(c);
        }
    }
    if is_prominent_button_style(face.style) {
        if let Some(accent) = effective_accent_rgba(snapshot, id, dark) {
            if (accent & 0xFF) != 0 {
                return Some(accent);
            }
        }
        return Some(0x0A84_FFFF);
    }
    Some(match face.style {
        11 if dark => 0xFFFF_FF1A,
        11 => 0xFFFF_FF26,
        _ if dark => 0x2626_29B3,
        _ => 0xFFFF_FFB3,
    })
}

/// Resolve the contrasting foreground ink (ARGB) for an uncoloured text/symbol node inside an
/// enabled prominent `Table::ButtonFace` (`filled`, `bordered-prominent`, `prominent-glass`,
/// `prominent-clear-glass`). Returns `None` outside prominent buttons, inside disabled default
/// prominent buttons (which fall back to muted `onSurface`), or behind an intermediate opaque fill.
#[cfg(exact_native)]
pub(crate) fn prominent_button_foreground_argb(
    snapshot: &Snapshot,
    id: u32,
    dark: bool,
) -> Option<u32> {
    let mut cur = snapshot.parent(id);
    for _ in 0..crate::MAX_SCENE_DEPTH {
        let Some(anc) = cur else { break };
        let Some(item) = snapshot.item(anc) else {
            break;
        };
        if let Some((face, _)) = snapshot.row::<ButtonFace>(anc) {
            if !is_prominent_button_style(face.style) {
                return None;
            }
            if is_disabled_default_button(snapshot, anc, item.node.flags) {
                return None;
            }
            let paint_bg = snapshot.row::<Paint>(anc).map_or(0, |(p, _)| {
                if dark {
                    p.background_dark
                } else {
                    p.background_light
                }
            });
            let fill_rgba = if (paint_bg & 0xFF) != 0 {
                paint_bg
            } else {
                button_face_background_rgba(snapshot, anc, item.node.flags, face, dark)?
            };
            let surface_rgba = if dark { 0x1212_14FF } else { 0xFFFF_FFFF };
            let effective = composite_rgba_over(fill_rgba, surface_rgba);
            // Saturated brand primaries (blue, red, purple, orange, green) use crisp white ink;
            // only genuinely bright/pastel/yellow prominent fills switch to black ink.
            return Some(if relative_luminance_rgba(effective) > 0.58 {
                0xFF00_0000
            } else {
                0xFFFF_FFFF
            });
        }
        // Stop if an intermediate container paints its own opaque surface (e.g., an inline badge).
        if snapshot.row::<Paint>(anc).is_some_and(|(p, _)| {
            let bg = if dark {
                p.background_dark
            } else {
                p.background_light
            };
            (bg & 0xFF) >= 0x80
        }) {
            return None;
        }
        cur = snapshot.parent(anc);
    }
    None
}

#[cfg(exact_native)]
fn composite_rgba_over(src: u32, dst: u32) -> u32 {
    let sa = (src & 0xFF) as f32 / 255.0;
    let da = (dst & 0xFF) as f32 / 255.0;
    let out_a = sa + da * (1.0 - sa);
    if out_a <= 0.0 {
        return 0;
    }
    let blend = |shift: u32| -> u32 {
        let s = ((src >> shift) & 0xFF) as f32;
        let d = ((dst >> shift) & 0xFF) as f32;
        let c = (s * sa + d * da * (1.0 - sa)) / out_a;
        c.round().clamp(0.0, 255.0) as u32
    };
    let r = blend(24);
    let g = blend(16);
    let b = blend(8);
    let a = (out_a * 255.0).round().clamp(0.0, 255.0) as u32;
    (r << 24) | (g << 16) | (b << 8) | a
}

#[cfg(exact_native)]
fn apply_translucent_fallback(
    fallback_rgba: u32,
    dark: bool,
    want_hairline: bool,
    bg: &mut u32,
    borders: &mut [f32; 4],
    colors: &mut [u32; 4],
) {
    let bg_alpha = *bg & 0xFF;
    let applied_fallback_bg = if bg_alpha == 0 && fallback_rgba != 0 {
        *bg = fallback_rgba;
        true
    } else if bg_alpha > 0 && bg_alpha < 0x40 && fallback_rgba != 0 {
        // A faint glaze authored over a blur material (e.g., 4% white over dark glass) needs the
        // opaque-elevated material surface underneath on Android HWUI so scrolled content behind
        // floating pills cannot bleed through.
        let elevated = (fallback_rgba & 0xFFFF_FF00) | (fallback_rgba & 0xFF).max(0xF5);
        *bg = composite_rgba_over(*bg, elevated);
        true
    } else {
        false
    };
    if applied_fallback_bg && want_hairline && *borders == [0.0; 4] {
        let hairline = if dark { 0xFFFF_FF2E } else { 0x0000_001F };
        *borders = [0.5; 4];
        *colors = [hairline; 4];
    }
}

/// Apply `Table::Material` and `Table::ButtonFace` paint/corner fallbacks in one pass.
#[cfg(exact_native)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_paint_fallbacks(
    snapshot: &Snapshot,
    id: u32,
    node: &Node,
    dark: bool,
    bg: &mut u32,
    borders: &mut [f32; 4],
    colors: &mut [u32; 4],
    radii: &mut [f32; 4],
) {
    if let Some((mat, _)) = snapshot.row::<Material>(id) {
        if let Some(rgba) = material_background_rgba(mat, dark) {
            apply_translucent_fallback(rgba, dark, true, bg, borders, colors);
        }
    }
    if let Some((face, _)) = snapshot.row::<ButtonFace>(id) {
        if let Some(rgba) = button_face_background_rgba(snapshot, id, node.flags, face, dark) {
            let hairline = !is_prominent_button_style(face.style);
            apply_translucent_fallback(rgba, dark, hairline, bg, borders, colors);
        }
        if *radii == [0.0; 4] {
            let r = if (face.flags & (1 << 5)) != 0 {
                face.corner_radius
            } else {
                match face.corner_style {
                    2 => 4.0,
                    3 => 8.0,
                    4 => 12.0,
                    5 => node.width.min(node.height) * 0.5,
                    _ if matches!(face.style, 4 | 8 | 9..=12) => 8.0,
                    _ => 0.0,
                }
            };
            if r > 0.0 {
                *radii = [r; 4];
            }
        }
    }
}

#[cfg(exact_native)]
impl crate::Session {
    pub(crate) fn apply_choice_paint(
        &self,
        node: &exact_scene::Node,
        dark: bool,
        bg: &mut u32,
        corners: &mut [f32; 4],
        bottom: &mut f32,
        bottom_color: &mut u32,
    ) {
        #[cfg(exact_dynamic_colours)]
        use crate::dynamic_colours::{argb_to_rgba, MaterialRole};
        use exact_scene::{state, Authored, Kind, Role, TabBarItem};

        let button = node.kind == Kind::Button as u32;
        if !button && !(crate::core_engine::TABS && node.kind == Kind::Pressable as u32) {
            return;
        }
        let Some((row, _)) = self.snapshot.row::<Authored>(node.node) else {
            return;
        };
        #[cfg(exact_dynamic_colours)]
        let color = |role| {
            self.dynamic_colours
                .palette
                .map(|p| argb_to_rgba(p.role(role, dark)))
        };

        // Material 3 uses secondary container for a selected segment and primary for the tab indicator.
        match Role::of(row.role) {
            Some(Role::Radio) if button && row.state & state::CHECKED != 0 && *bg & 0xff == 0 => {
                let fill = if dark { 0x4A44_58FF } else { 0xE8DE_F8FF };
                #[cfg(exact_dynamic_colours)]
                let fill = color(MaterialRole::SecondaryContainer).unwrap_or(fill);
                *bg = fill;
                *corners = [node.height.min(node.width) * 0.5; 4];
            }
            Some(Role::Tab) if row.state & state::SELECTED != 0 && *bottom == 0. => {
                // A projected tab can lay out its symbol and title as a pressable.
                if !button && self.snapshot.row::<TabBarItem>(node.node).is_none() {
                    return;
                }
                let ink = if dark { 0xD0BC_FFFF } else { 0x6750_A4FF };
                #[cfg(exact_dynamic_colours)]
                let ink = color(MaterialRole::Primary).unwrap_or(ink);
                *bottom = 3.;
                *bottom_color = ink;
            }
            _ => {}
        }
    }
}
