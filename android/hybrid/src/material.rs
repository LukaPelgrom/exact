//! Android control and surface paint (LLP 1172.001, LLP 1053.000, LLP 1069.011).

#[cfg(all(exact_scene_admission, any(exact_caret_color, exact_dynamic_colours)))]
use exact_scene::ScopeAccent;
#[cfg(exact_native)]
use exact_scene::{ButtonFace, Material, Node, Snapshot};
#[cfg(all(exact_native, exact_scene_admission))]
use exact_scene::{ColourScope, Revision, ScopeScheme, Table};
#[cfg(all(exact_native, exact_scene_admission))]
use std::collections::{BTreeSet, HashMap};

/// Mark the projected bars again when the room that a page leaves for one can differ.
#[cfg(feature = "material-tabs")]
pub(crate) fn tab_changes(
    rev: &exact_scene::Revision,
    snapshot: &Snapshot,
    mut mark: impl FnMut(u32, u8),
) {
    // A removed page uncovers another one, and padding can change only the scroll extent.
    let same = rev.nodes.is_empty() && rev.tab_bars.is_empty() && rev.entries.is_empty();
    if same && rev.scroll_extents.is_empty() && rev.removals.is_empty() {
        return;
    }
    for (bar, _) in snapshot.rows::<exact_scene::TabBar>().values() {
        mark(bar.node, crate::delta::MASK_GEOM);
    }
}

#[cfg(feature = "material-tabs")]
pub(crate) fn tab_flags(
    engine: &crate::core_engine::CoreEngine,
    snapshot: &Snapshot,
    id: u32,
    flags: u32,
) -> u32 {
    if !crate::core_engine::TABS {
        return flags;
    }
    let Some((bar, _)) = snapshot.row::<exact_scene::TabBar>(id) else {
        return flags;
    };
    if bar.hidden != 0 || bar.accessory != 0 {
        return flags;
    }
    match engine.tab_bar_slot(bar) {
        Some(true) => flags | crate::FLAG_TAB_BAR | crate::FLAG_TAB_SLOT,
        Some(false) => flags | crate::FLAG_TAB_BAR,
        None => flags,
    }
}

#[cfg(exact_scene_admission)]
#[derive(Clone, Copy, Default, PartialEq)]
pub(crate) struct ScopeKey {
    scheme: u32,
    #[cfg(exact_dynamic_colours)]
    accent: [u32; 3],
    #[cfg(exact_caret_color)]
    caret: [u32; 3],
}

#[cfg(exact_scene_admission)]
impl From<&ColourScope> for ScopeKey {
    fn from(row: &ColourScope) -> Self {
        Self {
            scheme: row.scheme,
            #[cfg(exact_dynamic_colours)]
            accent: [row.accent, row.light, row.dark],
            #[cfg(exact_caret_color)]
            caret: [row.caret, row.caret_light, row.caret_dark],
        }
    }
}

/// Nodes invalidated by `Table::ColourScope` updates across one revision.
#[cfg(exact_scene_admission)]
pub(crate) struct ScopeInvalidations {
    pub scheme: Vec<u32>,
    #[cfg(exact_caret_color)]
    pub caret: Vec<u32>,
    #[cfg(exact_dynamic_colours)]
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
        let key = ScopeKey::from(scope);
        if key != ScopeKey::default() {
            sent_scopes.insert(id, key);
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

/// Collect descendants whose effective colour scheme, caret or accent changed across `rev` or
/// due to reparenting existing same-generation subtrees (`reparented_roots`), updating
/// `sent_scopes` once. Stops at unchanged nested overrides (`P1`).
#[cfg(exact_scene_admission)]
pub(crate) fn collect_scope_invalidations(
    snapshot: &Snapshot,
    rev: &Revision,
    reparented_roots: &[u32],
    sent_scopes: &mut HashMap<u32, ScopeKey>,
) -> ScopeInvalidations {
    #[cfg(exact_caret_color)]
    let mut caret_roots = Vec::new();
    let mut scheme_roots: Vec<u32> = Vec::new();
    #[cfg(exact_dynamic_colours)]
    let mut accent_roots: Vec<u32> = Vec::new();
    for &id in reparented_roots {
        let scope = snapshot.row::<ColourScope>(id).map(|(s, _)| s);
        #[cfg(exact_caret_color)]
        if scope.is_none_or(|s| s.caret == ScopeAccent::Inherit as u32) {
            caret_roots.push(id);
        }
        if scope.is_none_or(|s| s.scheme == ScopeScheme::Inherit as u32) {
            scheme_roots.push(id);
        }
        #[cfg(exact_dynamic_colours)]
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
        #[cfg(exact_caret_color)]
        if prev.caret[0] != ScopeAccent::Inherit as u32 {
            caret_roots.push(id);
        }
        if prev.scheme != ScopeScheme::Inherit as u32 {
            scheme_roots.push(id);
        }
        #[cfg(exact_dynamic_colours)]
        if prev.accent[0] != ScopeAccent::Inherit as u32 {
            accent_roots.push(id);
        }
    }
    for row in &rev.scopes {
        let next = ScopeKey::from(row);
        let prev = if next == ScopeKey::default() {
            sent_scopes.remove(&row.node)
        } else {
            sent_scopes.insert(row.node, next)
        }
        .unwrap_or_default();
        #[cfg(exact_caret_color)]
        if next.caret != prev.caret {
            caret_roots.push(row.node);
        }
        if next.scheme != prev.scheme {
            scheme_roots.push(row.node);
        }
        #[cfg(exact_dynamic_colours)]
        if next.accent != prev.accent {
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
    #[cfg(exact_dynamic_colours)]
    let accent = walk(
        accent_roots,
        |s| s.accent != ScopeAccent::Inherit as u32,
        crate::dynamic_colours::node_follows_accent,
    );
    #[cfg(exact_caret_color)]
    let caret = walk(
        caret_roots,
        |s| s.caret != ScopeAccent::Inherit as u32,
        |snap, id| snap.row::<exact_scene::FieldHints>(id).is_some(),
    );
    ScopeInvalidations {
        scheme,
        #[cfg(exact_caret_color)]
        caret,
        #[cfg(exact_dynamic_colours)]
        accent,
    }
}

#[cfg(all(target_os = "android", exact_material_backdrop))]
#[no_mangle]
pub static EXACT_MATERIAL_BACKDROP: u8 = 1;

// Hostless sessions can load any plan. The APK selects the encoder and canvas together.
#[cfg(exact_native)]
pub(crate) const BACKDROPS: bool = cfg!(any(exact_material_backdrop, not(target_os = "android")));

#[cfg(exact_native)]
pub(crate) fn fallback_fill(
    snapshot: &Snapshot,
    id: u32,
    dark: bool,
    face: Option<&ButtonFace>,
) -> (u32, f32) {
    if let Some((mat, _)) = snapshot
        .row::<Material>(id)
        .filter(|(m, _)| m.material != 0)
    {
        let index = (mat.material - 1) as usize;
        let surface = || {
            exact_core_plan::vocab::MATERIALS
                .get(index)
                .and_then(|name| exact_core_plan::vocab::material(name))
        };
        let tint = if dark { mat.tint_dark } else { mat.tint_light };
        if mat.tinted != 0 && tint & 0xff != 0 {
            let blur = if BACKDROPS {
                surface().map_or(0., |m| m.blur)
            } else {
                0.
            };
            return (tint, blur);
        }
        let fallback = if dark { 0x2626_29B3 } else { 0xFFFF_FFB3 };
        let fill = surface().map_or(fallback, |m| {
            u32::from_be_bytes(if dark { m.dark } else { m.light })
        });
        return (fill, 0.0);
    }
    let Some(face) = face.filter(|f| matches!(f.style, 9..=12)) else {
        return (0, 0.);
    };
    let tint = if dark {
        face.tint_dark
    } else {
        face.tint_light
    };
    if face.flags & (1 << 6) != 0 && tint & 0xff != 0 {
        return (tint, 0.);
    }
    let fill = match face.style {
        10 | 12 => 0x0A84_FFCC,
        11 if dark => 0xFFFF_FF1A,
        11 => 0xFFFF_FF26,
        _ if dark => 0x2626_29B3,
        _ => 0xFFFF_FFB3,
    };
    (fill, 0.)
}

/// A fill behind glass masks the backdrop. Only an explicit translucent
/// glass tint on a clear surface requests a blur.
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
) -> f32 {
    let face = snapshot.row::<ButtonFace>(id).map(|(face, _)| face);
    let mut blur = 0.;
    if *bg & 0xff == 0 {
        let (fill, radius) = fallback_fill(snapshot, id, dark, face);
        if fill != 0 {
            *bg = fill;
            blur = radius;
            if *borders == [0.; 4] {
                *borders = [0.5; 4];
                *colors = [if dark { 0xFFFF_FF2E } else { 0x0000_001F }; 4];
            }
        }
    }
    #[cfg(exact_dynamic_colours)]
    if face.is_some_and(|f| f.style == 6) && *borders == [0.; 4] {
        *borders = [1.; 4];
    }
    if let Some(face) = face.filter(|_| *radii == [0.; 4]) {
        let r = if (face.flags & (1 << 5)) != 0 {
            face.corner_radius
        } else {
            match face.corner_style {
                2 => 4.0,
                3 => 8.0,
                4 => 12.0,
                5 => node.width.min(node.height) * 0.5,
                #[cfg(exact_dynamic_colours)]
                _ if matches!(face.style, 2..=4 | 6..=8) => node.width.min(node.height) * 0.5,
                _ if matches!(face.style, 9..=12) => 8.0,
                _ => 0.0,
            }
        };
        if r > 0.0 {
            *radii = [r; 4];
        }
    }
    blur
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
