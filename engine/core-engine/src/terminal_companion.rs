//! Revision-stamped companion metadata for `host/terminal` (LLP 1211 D3).
//!
//! Captured atomically alongside `take_revision()` and linked only when a host calls
//! [`CoreEngine::take_revision_with_terminal`], leaving `scene/tables/scene.json`
//! untouched and costing zero bytes in mobile and web builds (P9, P12).

use super::*;
use alloc::borrow::Cow;
use alloc::sync::Arc;
use exact_core::scene_delta::columns::Value as Column;
pub use exact_core_plan::terminal_surface::Sample as TerminalSurfaceSample;
use exact_engine_api::FieldAction;
use exact_schema::{AxisOffer, OverflowWrap, TextMeasureRequest, WhiteSpace};

/// Input method preferences carried alongside a field's value.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FieldPreferences {
    pub autofocus: bool,
    pub autocorrect: Option<String>,
    pub spellcheck: Option<bool>,
    pub text_replacement: Option<bool>,
    pub input_mode: Option<String>,
    pub max_length: Option<u32>,
    pub capitalization: Option<String>,
    pub completion: Option<String>,
    pub enter_key: Option<String>,
    pub read_only: bool,
    pub invalid: Option<String>,
    pub placeholder_colour: Option<[u32; 2]>,
}

fn preferences(row: &TextNode, colour: Option<[u32; 2]>) -> Option<Box<FieldPreferences>> {
    let prefs = FieldPreferences {
        autofocus: carried_bool(row, PropId::Autofocus),
        autocorrect: carried_str(row, PropId::Autocorrect),
        spellcheck: carried_str(row, PropId::Spellcheck).and_then(|v| v.parse().ok()),
        text_replacement: row.properties.flag(PropId::TextReplacement as u16),
        input_mode: carried_str(row, PropId::InputMode),
        max_length: carried_int(row, PropId::Maxlength).and_then(|n| u32::try_from(n).ok()),
        capitalization: carried_str(row, PropId::Autocapitalize),
        completion: carried_str(row, PropId::Autocomplete),
        enter_key: carried_str(row, PropId::EnterKeyHint),
        read_only: row.properties.flag(PropId::Editable as u16) == Some(false),
        invalid: carried_str(row, PropId::AccessibilityInvalid),
        placeholder_colour: colour,
    };
    (prefs != FieldPreferences::default()).then(|| Box::new(prefs))
}

/// Resolved paragraph facts for hosts using the compact scene catalogue.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ParagraphFacts {
    pub size: f32,
    pub family: u16,
    pub weight: u16,
    pub numeric: u8,
    pub line_height: Option<f32>,
    pub spacing: f32,
    pub clamp: u32,
    pub balance: bool,
    pub break_words: bool,
    pub rtl: Option<bool>,
}

impl ParagraphFacts {
    /// Resolve the ordered runs and emergency wrap policy together. Break-word
    /// keeps a word's intrinsic minimum, while anywhere can shrink it.
    pub fn measurement<'a>(request: &'a TextMeasureRequest<'_>) -> (Cow<'a, str>, bool) {
        let text = match request.runs {
            [run] => Cow::Borrowed(run.text.as_ref()),
            runs => Cow::Owned(runs.iter().map(|run| run.text.as_ref()).collect()),
        };
        let split = match request.paragraph.overflow_wrap {
            OverflowWrap::Normal => false,
            OverflowWrap::BreakWord => matches!(request.width, AxisOffer::Definite(_)),
            OverflowWrap::Anywhere => true,
        };
        (text, split)
    }

    /// Apply the same Markdown whitespace default when painting and measuring.
    pub fn wrapping(meta: Option<&TerminalNodeMeta>) -> (WhiteSpace, bool) {
        let Some(meta) = meta else {
            return Default::default();
        };
        let authored = viewport::compact_white_space(meta.white_space);
        let space = viewport::text_white_space(false, meta.markup_markdown, authored);
        (space, meta.paragraph.is_some_and(|p| p.break_words))
    }

    /// Hard lines with the same spaces for bitmap and platform labels.
    pub fn lines(text: &str, space: WhiteSpace) -> impl Iterator<Item = Cow<'_, str>> {
        let breaks = space.preserves() || space == WhiteSpace::PreLine;
        text.split(move |c| breaks && c == '\n').map(move |line| {
            if space.preserves() {
                return Cow::Borrowed(line);
            }
            let line = line.trim_ascii();
            // After trimming, every collapsible byte has a following byte.
            let collapse = line.as_bytes().windows(2).any(|pair| match pair[0] {
                b' ' => pair[1] == b' ',
                byte => byte.is_ascii_whitespace(),
            });
            if !collapse {
                return Cow::Borrowed(line);
            }
            let mut out = String::with_capacity(line.len());
            exact_core_plan::presentation::append_caption(&mut out, line, 0);
            Cow::Owned(out)
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NavigationFacts {
    pub bar: String,
    pub scroll: Option<String>,
}

fn navigation(row: &TextNode) -> Option<Box<NavigationFacts>> {
    let bar = string(row, StringProperty::NavigationBar)?;
    let scroll = string(row, StringProperty::NavigationScroll);
    Some(Box::new(NavigationFacts { bar, scroll }))
}

fn tint(row: &TextNode, paint: &exact_core_plan::paint::PaintInputs<'_>) -> Option<[u32; 2]> {
    use exact_core_plan::paint::Tint;
    match paint.tint? {
        Tint::Pair(pair) => Some(pair),
        Tint::Current => {
            let l = row.layout?;
            (l.text.colour() && !l.text.role_ink()).then(|| l.text.ink(l.color, l.dark))
        }
        Tint::Role(_) => None,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SnapFacts {
    pub axes: (bool, bool, bool),
    pub align: [u8; 2],
    pub margin: [i32; 4],
    pub padding: [i32; 4],
}

fn presentation<const SPARSE: bool>(
    core: &exact_core::CoreSession,
    row: &TextNode,
    style: &exact_core::style_ir::ComputedStyle,
    field: bool,
    meta: &mut TerminalNodeMeta,
) {
    use exact_core::style_ir::literal::{scroll_snap_align_along, scroll_snap_type_axes};
    let snap = style.snap();
    if snap != 0 {
        meta.snap = Some(SnapFacts {
            axes: scroll_snap_type_axes(snap & 15),
            margin: exact_core_plan::native_tables::scroll_edges(core, row.id, true),
            padding: exact_core_plan::native_tables::scroll_edges(core, row.id, false),
            align: [false, true].map(|y| scroll_snap_align_along(snap >> 4, y)),
        });
    }
    meta.sticky = row
        .layout
        .is_some_and(|l| l.sticky() && l.sticky_top_edge());
    meta.pointer_ignored = style.interactive() == Some(false);
    meta.font_slant = style.text.face.slant;
    meta.text_decoration_line = style.text_decoration_line();
    meta.white_space = style.white_space();
    meta.text_overflow = style.text_overflow();
    // A field has no text of its own, but its placeholder and editor need its type.
    if let Some(layout) = row.layout.filter(|_| !SPARSE || field || row.text != "") {
        let text = layout.text;
        let size = text.size(layout.font_size);
        let typo = style.measurement_typography().unwrap_or_default();
        meta.paragraph = Some(ParagraphFacts {
            size,
            family: text.face.family,
            weight: text.weight,
            numeric: text.face.numeric,
            line_height: text.start.line_height(size),
            spacing: f32::from_bits(typo.spacing),
            clamp: typo.clamp,
            balance: typo.text_wrap_style != 0,
            break_words: typo.overflow_wrap != 0,
            rtl: text.directed().then_some(layout.direction as u32 != 0),
        });
    }
}

/// Per-node presentation facts read by `host/terminal` alongside `exact_scene::Snapshot`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TerminalNodeMeta {
    pub id: Option<String>,
    pub test_id: Option<String>,
    pub href: Option<String>,
    pub head_title: Option<String>,
    pub live: Option<String>,
    pub dataset: Option<String>,
    pub has_gesture: bool,
    pub height_drag: bool,
    pub height_owner: bool,
    pub translation: Option<[f32; 2]>,
    pub scale: Option<f32>,
    pub controls: Option<String>,
    pub navigation: Option<Box<NavigationFacts>>,
    pub background_material: Option<String>,
    pub glass_tint: Option<[u32; 2]>,
    pub tint: Option<[u32; 2]>,
    pub placeholder: Option<String>,
    pub preferences: Option<Box<FieldPreferences>>,
    pub destructive: bool,
    pub popover: Option<Box<terminal_menus::Popover>>,
    #[cfg(feature = "shortcut-menu")]
    pub context_popover: Option<String>,
    #[cfg(feature = "shortcut-menu")]
    pub auto_menu: bool,
    pub dialog_command: Option<(String, String)>,
    pub toggle: bool,
    pub value: Option<String>,
    pub image_source: Option<String>,
    pub object_fit: u32,
    pub semantic_tag: Option<String>,
    pub aria_keyshortcuts: Option<String>,
    pub secure: bool,
    pub role_log: bool,
    pub aria_busy: bool,
    pub markup_markdown: bool,
    pub has_press: bool,
    pub has_hover: bool,
    pub sticky: bool,
    pub has_key: bool,
    pub has_submit: bool,
    pub negative_tab_index: bool,
    pub retain_focus: bool,
    pub border_style: [u8; 4],
    pub opacity: f32,
    pub text_decoration_line: u8,
    pub font_slant: u8,
    pub white_space: u8,
    pub text_overflow: u8,
    pub content_bottom: Option<f32>,
    pub pointer_ignored: bool,
    pub paragraph: Option<ParagraphFacts>,
    pub snap: Option<SnapFacts>,
}

/// A scene command and the chords this owner wins on one desktop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesktopCommand<K> {
    pub node: u32,
    pub generation: u32,
    pub placement: String,
    pub help: String,
    pub title: String,
    pub enabled: bool,
    pub checked: bool,
    /// The shortcuts this owner can actually use, in declaration order.
    pub keys: Vec<K>,
}

impl TerminalNodeMeta {
    /// An opaque box omitted from a sparse display.
    pub fn plain() -> Self {
        Self {
            opacity: 1.0,
            ..Default::default()
        }
    }
}

#[cfg(feature = "desktop-audio")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioTrack {
    pub node: u32,
    pub generation: u32,
    pub source: String,
    pub paused: bool,
}

#[cfg(feature = "desktop-audio")]
pub enum AudioEvent {
    Ended,
    Error,
    RateChanged,
    RateRefused,
    TimeUpdate(f64),
    DurationChange(f64),
}

/// Companion snapshot locked to a specific `exact_scene::Revision` sequence number.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TerminalCompanion {
    pub revision: u64,
    pub open_modals: Vec<String>,
    /// Repeated sites can share equal facts while keeping distinct input targets.
    pub nodes: BTreeMap<u32, Arc<TerminalNodeMeta>>,
    #[cfg(feature = "desktop-audio")]
    pub audio: BTreeMap<u32, AudioTrack>,
    /// Effective level per media node, only for elements with volume or muted.
    #[cfg(feature = "desktop-audio")]
    pub audio_volume: BTreeMap<u32, f64>,
    /// Requested speed for elements with an explicit playbackRate.
    #[cfg(feature = "desktop-audio")]
    pub audio_rate: BTreeMap<u32, f64>,
    pub insets: BTreeMap<u32, [f32; 4]>,
    pub scopes: BTreeMap<u32, exact_core_plan::paint::ColourScope>,
}

// Choose the higher-contrast ink after compositing translucent accents on the canvas.
#[cfg(not(any(target_os = "ios", exact_no_scene_colours)))]
fn contrast_ink(accent: u32, dark: bool) -> u32 {
    let [r, g, b, a] = accent.to_be_bytes();
    let alpha = f32::from(a) / 255.;
    let linear = |v: u8| {
        let c = f32::from(v) / 255. * alpha + if dark { 0. } else { 1. - alpha };
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let y = 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
    if (y + 0.05) / 0.05 >= 1.05 / (y + 0.05) {
        0x0000_00ff
    } else {
        0xffff_ffff
    }
}

impl TerminalCompanion {
    pub fn node(&self, id: u32) -> Option<&TerminalNodeMeta> {
        self.nodes.get(&id).map(Arc::as_ref)
    }

    /// Resolve neutral scene roles identically for a host and its drawing requests.
    #[cfg(not(any(target_os = "ios", exact_no_scene_colours)))]
    pub fn neutral_role(
        role: exact_scene::ColourRole,
        dark: bool,
        accent: Option<u32>,
    ) -> Option<u32> {
        let id = (role as u8).checked_sub(1)?;
        let r = exact_schema::metrics::role_of(id)?;
        let neutral = if dark {
            r.neutral_dark
        } else {
            r.neutral_light
        };
        if let Some(accent) = accent {
            use exact_scene::ColourRole::*;
            match role {
                AccentColor | LinkText | Link | Symbol | ButtonText => return Some(accent),
                Highlight => {
                    return Some((accent & !255) | ((accent & 255) * (neutral & 255) + 127) / 255)
                }
                AccentColorText => return Some(contrast_ink(accent, dark)),
                _ => {}
            }
        }
        Some(neutral)
    }

    pub fn retains_focus(&self, scene: &exact_scene::Snapshot, node: u32) -> bool {
        core::iter::successors(Some(node), |&n| scene.parent(n))
            .any(|n| self.nodes.get(&n).is_some_and(|meta| meta.retain_focus))
    }
}

fn string(row: &TextNode, field: StringProperty) -> Option<String> {
    row.properties.owned(field).ok().flatten()
}

fn href(row: &TextNode) -> Option<String> {
    string(row, StringProperty::Href).filter(|s| !s.is_empty())
}

fn carried_str(row: &TextNode, prop: PropId) -> Option<String> {
    carried::owned_text(&row.properties, prop)
}

fn menu_action(row: &TextNode) -> Option<(Option<String>, bool)> {
    let set = row.properties.carried()?;
    let text = |key| carried::column_text(set.as_ref(), key);
    let target = text(PropId::Popovertarget).and_then(|s| s.try_string().ok());
    if target.is_none() {
        text(PropId::Popover)?;
    }
    let hide = text(PropId::Popovertargetaction).is_some_and(|s| s.with_str(|a| a == "hide"));
    Some((target, hide))
}

fn carried_int(row: &TextNode, prop: PropId) -> Option<i64> {
    match row.properties.carried()?.get(prop as u16)? {
        Column::Int(n) => Some(*n),
        _ => None,
    }
}

fn negative_tab_index(row: &TextNode) -> bool {
    carried_int(row, PropId::TabIndex).is_some_and(|n| n < 0)
}

#[cfg(feature = "desktop-audio")]
fn audio_rate(row: &TextNode) -> Option<f64> {
    use exact_core::scene_delta::columns::Value;
    let rate = match row.properties.carried()?.get(PropId::PlaybackRate as u16)? {
        Value::Int(n) => *n as f64,
        Value::Float(bits) => f64::from_bits(*bits),
        _ => 1.,
    };
    Some(if rate.is_finite() {
        rate.clamp(0.25, 4.)
    } else {
        1.
    })
}

#[cfg(feature = "desktop-audio")]
fn audio_volume(row: &TextNode) -> Option<f64> {
    use exact_core::scene_delta::columns::Value;
    let set = row.properties.carried()?;
    if carried_bool(row, PropId::Muted) {
        return Some(0.);
    }
    let level = match set.get(PropId::Volume as u16) {
        Some(Value::Int(n)) => *n as f64,
        Some(Value::Float(bits)) => f64::from_bits(*bits),
        None => return set.get(PropId::Muted as u16).map(|_| 1.),
        _ => return Some(0.),
    };
    Some(if level.is_finite() {
        level.clamp(0., 1.)
    } else {
        0.
    })
}

fn carried_bool(row: &TextNode, prop: PropId) -> bool {
    let columns = row.properties.carried();
    match columns.as_ref().and_then(|set| set.get(prop as u16)) {
        Some(Column::Bool(value)) => *value,
        Some(Column::Str(text)) => text.with_str(|s| s.eq_ignore_ascii_case("true")),
        _ => false,
    }
}

// List identity and accessibility ordinals belong to the scene. They do
// not carry extra companion fields. Unknown columns take the full path.
fn carried_metadata(row: &TextNode, meta: &mut TerminalNodeMeta) -> bool {
    use PropId::{AccessibilityPosInSet, AccessibilitySetSize, ListItemKey};
    let Some(set) = row.properties.carried() else {
        return false;
    };
    if set.rows().iter().all(|(id, _)| {
        matches!(
            PropId::from_wire(*id),
            Some(AccessibilityPosInSet | AccessibilitySetSize | ListItemKey)
        )
    }) {
        return false;
    }
    meta.controls = carried_str(row, PropId::AccessibilityControls);
    #[cfg(feature = "shortcut-menu")]
    {
        meta.context_popover = carried_str(row, PropId::ContextPopover);
        meta.auto_menu = row.properties.has_role_token("menu")
            && carried_str(row, PropId::Popover).as_deref() == Some("auto");
    }
    meta.live = carried_str(row, PropId::AccessibilityLive);
    meta.dataset = carried_str(row, PropId::Dataset);
    meta.height_drag = carried_str(row, PropId::HeightDragFor).is_some();
    meta.head_title = carried_str(row, PropId::HeadTitle);
    meta.aria_keyshortcuts = carried_str(row, PropId::AccessibilityKeyShortcuts);
    meta.negative_tab_index = negative_tab_index(row);
    meta.retain_focus = carried_bool(row, PropId::RetainFocus);
    meta.aria_busy = carried_bool(row, PropId::AccessibilityBusy);
    meta.markup_markdown = carried::markdown_in(Some(set.as_ref()));
    meta.background_material = carried_str(row, PropId::BackgroundMaterial);
    meta.dialog_command =
        carried_str(row, PropId::Command).zip(carried_str(row, PropId::Commandfor));
    meta.destructive = carried_bool(row, PropId::Destructive);
    meta.toggle = set.get(PropId::AccessibilityPressed as u16).is_some();
    true
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    /// Construct a `CoreEngine` configured for a terminal plan using
    /// `exact_core_link::terminal()` (`StyleColumn::Terminal` + cell-quantized layout).
    pub fn open_terminal(
        plan: Plan,
        id: u64,
        platform: Box<dyn exact_scene::text::StyledPlatform>,
        viewport: Viewport,
        links: Links,
    ) -> Result<Self, String> {
        Self::product(
            plan,
            id,
            HostInputs {
                viewport,
                platform,
                column: exact_core_plan::StyleColumn::Terminal,
            },
            links,
        )
    }

    /// Bind a fixed population to the numbers issued to its mounted slots.
    pub fn project_positions(&mut self) -> Option<()> {
        self.session
            .as_mut()?
            .project_positions(|slot| self.view.numbers.held(slot))
    }

    pub fn presentation_offsets(&self) -> Option<(u64, &[(u32, i16, i16)])> {
        self.session.as_ref()?.presentation_offsets()
    }

    /// Dialog IDs currently opened via `showModal(...)`.
    pub fn open_modals(&self) -> Vec<String> {
        self.session
            .as_ref()
            .and_then(|s| s.open_modals())
            .map(<[String]>::to_vec)
            .unwrap_or_default()
    }

    /// Update the synchronous `exactSurface("terminal")` resource sample without triggering
    /// a layout resize (LLP 1211 D6).
    pub fn update_terminal_surface(
        &mut self,
        sample: TerminalSurfaceSample,
    ) -> Result<bool, String> {
        let Some(session) = self.session.as_mut() else {
            return Ok(false);
        };
        let changed = session
            .update_terminal_surface(sample)
            .map_err(|e| format!("terminal surface update failed: {e:?}"))?;
        if changed {
            self.view.status.changed(false);
        }
        Ok(changed)
    }

    /// Take the next pending scene revision paired atomically with its revision-stamped
    /// [`TerminalCompanion`] metadata (LLP 1211 D3).
    pub fn take_revision_with_terminal(
        &mut self,
        previous: Option<&TerminalCompanion>,
    ) -> Result<Option<(Revision, TerminalCompanion)>, String> {
        self.take_companion::<false>(previous)
    }

    /// The direct mount takes these roots alongside a display revision.
    #[cfg(any(
        target_os = "linux",
        target_os = "windows",
        all(target_os = "macos", not(exact_host_appkit))
    ))]
    pub fn inactive_panes(&self) -> Option<impl Iterator<Item = u32> + '_> {
        (ROUTES && !self.plan.route_splits.is_empty()).then(|| {
            let panes = self.session.iter().flat_map(Session::inactive_panes);
            panes.filter_map(|id| self.view.numbers.held(id))
        })
    }

    /// The pixel painter reads plain, passive boxes directly from the scene.
    /// Their missing companion entry means opaque, with no extra properties.
    pub fn take_revision_with_display(
        &mut self,
        previous: Option<&TerminalCompanion>,
    ) -> Result<Option<(Revision, TerminalCompanion)>, String> {
        self.take_companion::<true>(previous)
    }

    fn take_companion<const SPARSE: bool>(
        &mut self,
        previous: Option<&TerminalCompanion>,
    ) -> Result<Option<(Revision, TerminalCompanion)>, String> {
        // The first publication selects the presenter for this scene. Both
        // companion hosts resolve menu targets and track open modals themselves.
        #[cfg(exact_native)]
        if self.view.last.is_none() {
            self.view.sites.dialogs = false;
        }
        let mut walked = false;
        let rev = match self.take_revision_observing_edits(|_| walked = true)? {
            Some(rev) => rev,
            None if walked
                && previous.is_some_and(|p| self.has_terminal_metadata_change::<SPARSE>(p)) =>
            {
                self.metadata_revision()?
            }
            None => return Ok(None),
        };
        let companion = self.extract_terminal_companion::<SPARSE>(rev.header.revision);
        Ok(Some((rev, companion)))
    }

    #[cfg(feature = "desktop-audio")]
    fn track(&self, node: u32, row: &TextNode) -> Option<AudioTrack> {
        let props = row.properties.carried()?;
        Some(AudioTrack {
            node,
            generation: self.slot_generation(row.id)?,
            source: carried_str(row, PropId::Src).unwrap_or_default(),
            paused: !matches!(props.get(PropId::Paused as u16), Some(Column::Bool(false))),
        })
    }

    /// What the plan says of a dialog, or of a part of one: its `closedby` rule
    /// and which part of an alert it is.
    #[cfg(feature = "dialog-facts")]
    pub fn dialog_facts(&self, node: u32, generation: u32) -> [Option<String>; 2] {
        let row = self.shown_row(node, generation);
        [PropId::Closedby, PropId::AlertPart].map(|id| carried_str(row.as_ref()?, id))
    }

    pub(super) fn shown_row(&self, node: u32, generation: u32) -> Option<TextNode> {
        let (session, slot) = self.shown_node(node, generation)?;
        session.reader().get(slot)
    }

    /// The presenter must also reject callbacks from a superseded load of the same source.
    #[cfg(feature = "desktop-audio")]
    pub fn audio_event(&mut self, track: &AudioTrack, event: AudioEvent) -> Result<(), String> {
        let Some(row) = self.shown_row(track.node, track.generation) else {
            return Ok(());
        };
        let media = self
            .session
            .as_ref()
            .and_then(|session| self.view.sites.site(session.core(), row.id));
        if !matches!(media, Some((exact_scene::Kind::Video, _)))
            || carried_str(&row, PropId::Src).as_deref().unwrap_or("") != track.source
        {
            return Ok(());
        }
        match event {
            AudioEvent::RateChanged => {
                self.companion_event(track.node, EventKind::Ratechange, None)
            }
            AudioEvent::RateRefused => self.companion_event(
                track.node,
                EventKind::Error,
                Some(Value::str("playbackRate")),
            ),
            AudioEvent::Ended => self.companion_event(track.node, EventKind::Ended, None),
            AudioEvent::Error => {
                self.companion_event(track.node, EventKind::Error, Some(Value::str("error")))
            }
            AudioEvent::TimeUpdate(s) | AudioEvent::DurationChange(s) => {
                let kind = match event {
                    AudioEvent::TimeUpdate(_) if s >= 0.0 => EventKind::Timeupdate,
                    AudioEvent::DurationChange(_) if s > 0.0 => EventKind::Durationchange,
                    _ => return Ok(()),
                };
                if !s.is_finite() {
                    return Ok(());
                }
                self.companion_event(track.node, kind, Some(Value::Number(s)))
            }
        }
    }

    fn has_terminal_metadata_change<const SPARSE: bool>(
        &self,
        previous: &TerminalCompanion,
    ) -> bool {
        let Some(session) = self.session.as_ref() else {
            return false;
        };
        let reader = session.style_reader();
        let Some(updates) = reader
            .pending_updates()
            .or_else(|| reader.pending_change().map(|c| c.updated))
        else {
            return false;
        };
        let plain = TerminalNodeMeta::plain();
        for row in &updates {
            let Some(node_num) = self.view.numbers.held(row.id) else {
                continue;
            };
            let prev = match previous.node(node_num) {
                Some(meta) => meta,
                None if SPARSE => &plain,
                None => continue,
            };
            #[cfg(feature = "desktop-audio")]
            if let Some(old) = previous.audio.get(&node_num) {
                if self.track(node_num, row).as_ref() != Some(old)
                    || audio_volume(row) != previous.audio_volume.get(&node_num).copied()
                    || audio_rate(row) != previous.audio_rate.get(&node_num).copied()
                {
                    return true;
                }
            }
            if negative_tab_index(row) != prev.negative_tab_index
                || carried_bool(row, PropId::RetainFocus) != prev.retain_focus
                || carried_str(row, PropId::Dataset) != prev.dataset
                || menu_action(row).as_ref().map(|(t, h)| (t, *h))
                    != prev.popover.as_deref().map(|p| (&p.target, p.hide))
                || string(row, StringProperty::Id) != prev.id
            {
                return true;
            }
            let Some((kind, site)) = self.view.sites.site(session.core(), row.id) else {
                continue;
            };
            let frame = reader.host_frame(row);
            let paint = reader.paint(site.declaration, row, [frame[2], frame[3]]);
            if preferences(row, paint.as_ref().and_then(|p| p.placeholder)) != prev.preferences
                || carried::markdown_in(row.properties.carried().as_deref()) != prev.markup_markdown
                || navigation(row) != prev.navigation
                || carried_str(row, PropId::HeadTitle) != prev.head_title
                || carried_str(row, PropId::AccessibilityKeyShortcuts) != prev.aria_keyshortcuts
                // Advisory titles are read on demand by command presenters.
                || carried_str(row, PropId::Title).is_some()
                || carried_str(row, PropId::AccessibilityLive) != prev.live
                || carried_str(row, PropId::AccessibilityControls) != prev.controls
                || href(row) != prev.href
                || string(row, StringProperty::ImageSource)
                    != prev.image_source
                || paint.as_ref().map_or(0, |p| p.object_fit) != prev.object_fit
                || carried_str(row, PropId::BackgroundMaterial) != prev.background_material
                || paint.as_ref().and_then(|p| p.glass_tint) != prev.glass_tint
                || paint.as_ref().and_then(|p| tint(row, p)) != prev.tint
                || paint.as_ref().and_then(|p| p.colour_scope()) != previous.scopes.get(&node_num).copied()
                || reader.reader_extended(row.id).and_then(|e| e.content_insets()) != previous.insets.get(&node_num).copied()
                || carried_bool(row, PropId::Destructive) != prev.destructive
            {
                return true;
            }
            let mut opacity = 1.0;
            if let Some(style) = reader.computed_style(row.id) {
                opacity = style.opacity();
                let mut next = TerminalNodeMeta::default();
                let field = kind == exact_scene::Kind::Field;
                presentation::<SPARSE>(session.core(), row, &style, field, &mut next);
                if next.paragraph != prev.paragraph
                    || next.snap != prev.snap
                    || next.sticky != prev.sticky
                    || next.pointer_ignored != prev.pointer_ignored
                    || next.font_slant != prev.font_slant
                    || next.text_decoration_line != prev.text_decoration_line
                    || next.white_space != prev.white_space
                    || next.text_overflow != prev.text_overflow
                {
                    return true;
                }
            }
            let next = paint.and_then(|p| p.opacity).unwrap_or(opacity);
            if next.to_bits() != prev.opacity.to_bits() {
                return true;
            }
        }
        false
    }

    /// Drain host commands emitted by committed actions (`close`, `openURL`,
    /// `scrollIntoView`, `scrollBy`, `focus`, `blur`, `setScheme`, `showModal`).
    pub fn drain_terminal_commands(&mut self) -> Vec<(String, Vec<Value>)> {
        let mut out = Vec::new();
        if const { SELECT & exact_core_plan::HOST_COMMANDS != 0 } {
            use crate::HostCommand::*;

            let text = |s: &str| alloc::vec![Value::str(s)];
            for cmd in core::mem::take(&mut self.window.pending_host_commands) {
                let (name, args) = match cmd {
                    #[cfg(exact_mac_text_export)]
                    TextExport(..) => continue,
                    // The terminal collects its own scroll commands.
                    Share(_) | SetPageZoom(_) | RevealInsets(..) | TextRange(..)
                    | RemoveAllRanges | ScrollBy(..) | Reveal(..) => continue,
                    FocusWindow => ("focus", Vec::new()),
                    HideWindow => ("hideWindow", Vec::new()),
                    ExitFullscreen => ("exitFullscreen", Vec::new()),
                    SetWindowOpacity(bits) => {
                        let value = Value::Number(f32::from_bits(bits).into());
                        ("setWindowOpacity", alloc::vec![value])
                    }
                    Focus(id) => ("focus", text(&id)),
                    ReplaceText(..) => {
                        unreachable!("range replacement is only drained on Apple hosts")
                    }
                    SelectText(id) => ("selectText", text(&id)),
                    Blur => ("blur", Vec::new()),
                    #[cfg(any(exact_modal_blur, not(exact_core_product)))]
                    BlurBeforeModal(_) => ("blur", Vec::new()),
                    #[cfg(exact_field_commands)]
                    BlurField(id) => ("blur", text(&id)),
                    OpenUrl(url) => ("openURL", text(&url)),
                    SetScheme(scheme) => {
                        let name = match scheme {
                            1 => "light",
                            2 => "dark",
                            _ => "system",
                        };
                        ("setScheme", text(name))
                    }
                };
                out.push((name.into(), args));
            }
        }
        if let Some(s) = self.session.as_mut() {
            out.extend(s.drain_commands());
        }
        out
    }

    /// Dispatch a keyboard chord to `node` (bubbling through ancestors up to `modal_node`
    /// when a modal dialog is active). Returns `Ok(true)` only when a bound `key` handler
    /// actually mutated state, enqueued a host command, or changed open modals — so an
    /// unhandled chord falls through cleanly to host `Ctrl-C`, `Tab`, and `Escape`.
    pub fn dispatch_terminal_key(
        &mut self,
        node: Option<u32>,
        modal_node: Option<u32>,
        chord: &str,
    ) -> Result<bool, String> {
        self.dispatch_display_key(node, modal_node, chord, None)
    }

    /// Desktop input has a key name, separate Shift, Control, Alt and Meta
    /// states, and a repeat flag. A terminal supplies one encoded chord.
    pub fn dispatch_display_key(
        &mut self,
        node: Option<u32>,
        modal_node: Option<u32>,
        key: &str,
        stroke: Option<([bool; 4], bool)>,
    ) -> Result<bool, String> {
        let Some(session) = self.session.as_mut() else {
            return Ok(false);
        };
        let reader = session.reader();
        let resolve = |n| self.view.numbers.resolve(&reader, n);
        let modal = modal_node.and_then(resolve);
        let handles = |slot| session.handler(slot, EventKind::Key).is_some();
        // A modal bounds the search and takes keys when it has no focused child.
        let target = node
            .and_then(resolve)
            .and_then(|id| reader.ancestor(id, |slot| Some(slot) == modal || handles(slot)));
        let roots = &self.view.sites.roots;
        let chosen = match target.or(modal) {
            Some(id) => handles(id).then_some(id),
            None => roots.iter().copied().find(|&id| handles(id)),
        };
        let Some(slot) = chosen else { return Ok(false) };
        let cmds_before = session.commands().len();
        let font_before = session.root_font_preference();
        let modals_before = session.open_modals().map(<[String]>::to_vec);
        let work_before = session.queued_terminal_work_count();
        let changed = session
            .dispatch_terminal_key(slot, key, || match stroke {
                Some((held, repeat)) => {
                    crate::carried::keyboard_record(key, held, ("", repeat, false))
                }
                None => crate::carried::keyboard_event(key, None).1,
            })
            .map_err(|e| format!("key dispatch failed: {e:?}"))?;
        let acted = !changed.is_empty()
            || session.root_font_preference() != font_before
            || session.commands().len() > cmds_before
            || session.open_modals().map(<[String]>::to_vec) != modals_before
            || session.queued_terminal_work_count() > work_before;
        if acted {
            self.after_companion_event(&changed);
        }
        Ok(acted)
    }

    /// Programmatically close an open modal `id` without firing `EventKind::Cancel`.
    pub fn close_terminal_modal_silently(&mut self, modal_id: &str) -> bool {
        let session = self.session.as_mut();
        let closed = session.is_some_and(|s| s.close_modal(modal_id));
        if closed {
            self.view.status.changed(false);
        }
        closed
    }

    /// The Linux host sends Cancel before dismissing and Close only after a transition.
    pub fn terminal_dialog_event(&mut self, node: u32, cancel: bool) -> Result<(), String> {
        use EventKind::{Cancel, Close};
        self.companion_event(node, if cancel { Cancel } else { Close }, None)
    }

    pub fn terminal_handles_field(&self, node: u32, action: &FieldAction) -> bool {
        use EventKind::{Blur, Focus};
        let Some((session, id)) = self.mounted_node(node) else {
            return false;
        };
        let kind = crate::input::field_kind(action);
        let direct = session.handler(id, kind).is_some();
        if direct || !self.view.sites.focus_bubbles || !matches!(kind, Focus | Blur) {
            return direct;
        }
        let (_, bubble) = submit::focus_events(kind == Focus);
        let listens = |slot| session.handler(slot, bubble).is_some();
        session.reader().ancestor(id, listens).is_some()
    }

    pub fn terminal_submit(&mut self, node: u32) -> Result<(), String> {
        self.companion_event(node, EventKind::Submit, None)
    }

    /// Read command properties on demand for presenters without native side
    /// tables. Resolve aliases before choosing the first enabled owner.
    pub fn desktop_commands<K: Clone + Ord>(
        &self,
        scene: &exact_scene::Snapshot,
        eligible: impl Fn(u32) -> bool,
        normalize: impl Fn(&str) -> Option<K>,
    ) -> Vec<DesktopCommand<K>> {
        use exact_scene::{flag, state, Authored};
        let Some(session) = self.session.as_ref() else {
            return Vec::new();
        };
        let reader = session.reader();
        let mut claimed = alloc::collections::BTreeSet::new();
        scene
            .reading_order()
            .into_iter()
            .filter_map(|node| {
                let slot = self.view.numbers.resolve(&reader, node)?;
                let row = reader.get(slot)?;
                let placement = carried_str(&row, PropId::MenuPlacement);
                let shortcuts = carried_str(&row, PropId::AccessibilityKeyShortcuts);
                let help = carried_str(&row, PropId::Title);
                let command = placement.is_some() || shortcuts.is_some() || help.is_some();
                if !command || !eligible(node) {
                    return None;
                }
                let item = scene.item(node)?.node;
                let flags = scene.row::<Authored>(node).map_or(0, |(a, _)| a.state);
                let enabled = item.flags & flag::DISABLED == 0;
                let keys = shortcuts
                    .as_deref()
                    .filter(|_| enabled)
                    .unwrap_or_default()
                    .split_ascii_whitespace()
                    .filter_map(&normalize)
                    .filter(|key| claimed.insert(key.clone()))
                    .collect();
                Some(DesktopCommand {
                    node,
                    generation: item.generation,
                    placement: placement.unwrap_or_default(),
                    help: help.unwrap_or_default(),
                    title: scene.name(node).unwrap_or_default(),
                    enabled,
                    checked: flags & (state::CHECKED | state::PRESSED | state::SELECTED) != 0,
                    keys,
                })
            })
            .collect()
    }

    /// The authored padding of a mounted node, from its top edge clockwise.
    /// Percentages count as none.
    pub fn terminal_padding(&self, node: u32) -> Option<[f32; 4]> {
        let (session, slot) = self.mounted_node(node)?;
        let style = session.style_reader().computed_style(slot)?.padding;
        Some(style.map(|edge| crate::carried::spacing(edge).unwrap_or(0.)))
    }

    /// Resolve one current scene node through its compiled declaration.
    pub fn terminal_region(
        &self,
        node: u32,
        sites: &[exact_core_plan::remote::Site],
    ) -> Option<(usize, exact_core_plan::remote::Content<'_>)> {
        let (session, slot) = self.mounted_node(node)?;
        exact_core_plan::remote::mounted(session, slot, sites)
    }

    pub fn terminal_reorders(&self) -> Vec<ReorderPart> {
        let Some(session) = self.session.as_ref() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        reorder::collect_reorder(
            &session.style_reader(),
            &session.reader(),
            &self.view.numbers,
            |slot| self.is_list(session, slot),
            |part| out.push(part),
        );
        out
    }

    pub fn terminal_reorder(
        &mut self,
        node: u32,
        generation: u32,
        payload: &str,
    ) -> Result<(), String> {
        let Some((target, args)) = exact_scene::parse_reorder_drop_payload(payload)
            .and_then(|p| self.prepare_drop(node, generation, p))
        else {
            return Ok(());
        };
        self.companion_dispatch_at(target, EventKind::Reorderdrop, None, &args)
    }

    pub fn terminal_gesture(
        &mut self,
        node: u32,
        event: EventKind,
        args: &[Value],
    ) -> Result<(), String> {
        use EventKind::*;
        match (event, args) {
            (Swipeleft | Swiperight | Longpress | Dblclick, [])
            | (Transformrelease, [_, _, _, _, _, _])
            | (Detentrelease | Heightrelease | Panrelease, [_, _]) => {
                self.companion_dispatch(node, event, None, args)
            }
            _ => Err("invalid companion gesture".into()),
        }
    }

    // Text delivery already falls back to change when there is no input
    // handler. Only a field with both handlers needs a separate commit.
    pub fn terminal_needs_commit(&self, node: u32) -> bool {
        self.mounted_node(node).is_some_and(|(session, slot)| {
            session.handler(slot, EventKind::Input).is_some()
                && session.handler(slot, EventKind::Change).is_some()
        })
    }

    pub fn terminal_change(&mut self, node: u32, text: &str) -> Result<(), String> {
        self.companion_event(node, EventKind::Change, Some(Value::str(text)))
    }

    pub fn terminal_focus(&mut self, node: u32, entered: bool) -> Result<(), String> {
        let Some((_, id)) = self.mounted_node(node) else {
            return Ok(());
        };
        let route = self
            .focus_route(id, entered)
            .map_err(|e| format!("invalid focus target: {e:?}"))?;
        for (slot, event, payload) in route {
            if self.focus_listener_live(slot) {
                self.companion_dispatch_at(slot, event, payload, &[])?;
            }
        }
        Ok(())
    }

    /// For displays that admit one permanent root listener.
    pub fn dispatch_before_unload(&mut self) -> Result<bool, String> {
        let event = exact_plan::EventKind::Beforeunload;
        let Some(slot) = self.view.sites.roots.iter().copied().find(|&root| {
            self.session
                .as_ref()
                .is_some_and(|s| s.handler(root, event).is_some())
        }) else {
            return Ok(false);
        };
        self.companion_dispatch_at(slot, event, None, &[])?;
        Ok(true)
    }

    pub fn terminal_context_menu(&mut self, node: u32) -> Result<(), String> {
        self.companion_event(node, EventKind::Contextmenu, None)
    }

    pub fn terminal_hover(&mut self, node: u32, entered: bool) -> Result<(), String> {
        self.companion_event(node, EventKind::Hover, Some(Value::Bool(entered)))
    }

    pub(super) fn companion_event(
        &mut self,
        node: u32,
        event: EventKind,
        payload: Option<Value>,
    ) -> Result<(), String> {
        self.companion_dispatch(node, event, payload, &[])
    }

    fn companion_dispatch(
        &mut self,
        node: u32,
        event: EventKind,
        payload: Option<Value>,
        args: &[Value],
    ) -> Result<(), String> {
        let Some((session, slot)) = self.mounted_node(node) else {
            return Ok(());
        };
        if session.handler(slot, event).is_none() {
            return Ok(());
        }
        self.companion_dispatch_at(slot, event, payload, args)
    }

    fn companion_dispatch_at(
        &mut self,
        slot: exact_core::SlotId,
        event: EventKind,
        payload: Option<Value>,
        args: &[Value],
    ) -> Result<(), String> {
        self.sync_geometry_frames();
        let session = self.session.as_mut().expect("mounted target");
        let changed = if args.is_empty() {
            session.dispatch_at(slot, event, payload, None)
        } else {
            session.dispatch_at_args(slot, event, args, None)
        }
        .map_err(|e| format!("companion dispatch failed: {e:?}"))?;
        self.after_companion_event(&changed);
        Ok(())
    }

    pub(super) fn after_companion_event(&mut self, changed: &[exact_plan::SlotsId]) {
        if self.session.is_none() {
            return;
        }
        let routed = self.router_changed(changed);
        if routed {
            self.reproject(self.window.split_geometry());
        }
        self.view.status.changed(routed);
    }

    /// Drain only editor requests. Dialog effects still belong to the modal presenter.
    pub fn take_editor_commands(&mut self) -> Vec<(String, crate::EditorCommand)> {
        let Some(session) = self.session.as_mut() else {
            return Vec::new();
        };
        session
            .drain_matching_commands(|name| exact_core_plan::text_method(name).is_some())
            .into_iter()
            .filter_map(|(name, args)| crate::EditorCommand::read(&name, &args))
            .collect()
    }

    /// Consume desktop modal effects after the presentation catches up.
    /// A close and reopen can leave the stack and scene looking unchanged.
    pub fn take_terminal_dialog_change(&mut self) -> bool {
        self.session.as_mut().is_some_and(|s| {
            !s.drain_matching_commands(|name| matches!(name, "showModal" | "close"))
                .is_empty()
        })
    }

    pub fn show_terminal_modal(&mut self, id: &str) {
        if let Some(session) = self.session.as_mut() {
            session.open_modal(id);
            self.view.status.changed(false);
        }
    }

    /// The terminal host sends Cancel on dismissal.
    pub fn dismiss_terminal_modal(
        &mut self,
        modal_id: &str,
        dialog_node: Option<u32>,
    ) -> Result<bool, String> {
        let closed = self.close_terminal_modal_silently(modal_id);
        if let (true, Some(node)) = (closed, dialog_node) {
            self.terminal_dialog_event(node, true)?;
        }
        Ok(closed)
    }

    pub(super) fn extract_terminal_companion<const SPARSE: bool>(
        &self,
        revision: u64,
    ) -> TerminalCompanion {
        let mut companion = TerminalCompanion {
            revision,
            open_modals: self.open_modals(),
            ..Default::default()
        };
        let Some(session) = self.session.as_ref() else {
            return companion;
        };
        let reader = session.style_reader();
        let raw_reader = session.reader();
        let mut sheets = Vec::new();
        let mut last = BTreeMap::<u32, Arc<TerminalNodeMeta>>::new();
        let plain = TerminalNodeMeta::plain();
        let mut append = |item: &exact_scene::Item, row: &TextNode| {
            let node_num = item.node.node;
            let box_size = [item.node.width, item.node.height];
            let slot_id = row.id;
            let mut meta = TerminalNodeMeta::plain();
            meta.id = string(row, StringProperty::Id);
            meta.test_id = string(row, StringProperty::TestId);
            let sites = &self.view.sites;
            let mut site_info = sites.authored(slot_id);
            let repeated = site_info.is_none();
            if repeated {
                let (decl, name) = session.display_site(slot_id);
                site_info = decl.and_then(|d| sites.repeated_site(d));
                meta.test_id = meta.test_id.or_else(|| name.map(str::to_owned));
            } else if meta.test_id.is_none() {
                meta.test_id = session.role(slot_id).and_then(|r| r.1).map(str::to_owned);
            }
            meta.href = href(row);
            let carried = carried_metadata(row, &mut meta);
            meta.placeholder = string(row, StringProperty::Placeholder);
            meta.value = string(row, StringProperty::Value);
            meta.image_source = string(row, StringProperty::ImageSource);
            meta.semantic_tag = string(row, StringProperty::SemanticTag);
            #[cfg(feature = "desktop-audio")]
            if matches!(site_info, Some((exact_scene::Kind::Video, _))) {
                if let Some(track) = self.track(node_num, row) {
                    if meta.semantic_tag.as_deref() != Some("audio") {
                        meta.image_source = Some(track.source.clone());
                    }
                    companion.audio.insert(node_num, track);
                    if let Some(rate) = audio_rate(row) {
                        companion.audio_rate.insert(node_num, rate);
                    }
                    if let Some(level) = audio_volume(row) {
                        companion.audio_volume.insert(node_num, level);
                    }
                }
            }
            meta.role_log = row.properties.role() == Some(exact_scene::Role::Log as u32)
                || row.properties.has_role_token("log");
            if let Some((_, site)) = site_info {
                let ctrl = self.view.sites.control(site);
                meta.secure = ctrl.is_some_and(|t| t.eq_ignore_ascii_case("password"));
                if site.declaration != exact_core_plan::lists::VIEW {
                    let declaration = self.plan.node(exact_plan::NodesId(site.declaration));
                    if carried {
                        if let Some((target, hide)) = menu_action(row) {
                            meta.popover = Some(Box::new(terminal_menus::Popover {
                                site: site.declaration,
                                target,
                                hide,
                                right: declaration.bindings.iter().any(|id| {
                                    let b = self.plan.binding(id);
                                    b.kind == exact_plan::BindingKind::Style
                                        && b.id == exact_schema::StyleId::PositionArea as u16
                                }),
                            }));
                        }
                        meta.has_gesture = meta.dataset.is_some()
                            && exact_core_plan::presentation::has_gesture(&self.plan, &declaration);
                    }
                    for h in declaration.handlers.iter() {
                        match self.plan.handler(h).event {
                            EventKind::Press => meta.has_press = true,
                            EventKind::Hover => meta.has_hover = true,
                            EventKind::Key => meta.has_key = true,
                            EventKind::Submit => meta.has_submit = true,
                            _ => {}
                        }
                    }
                }
            }
            if let Some(style) = reader.computed_style(slot_id) {
                meta.border_style = style.border_style;
                meta.opacity = style.opacity();
                let field = item.node.kind == exact_scene::Kind::Field as u32;
                presentation::<SPARSE>(session.core(), row, &style, field, &mut meta);
            }
            let paint =
                site_info.and_then(|(_, site)| reader.paint(site.declaration, row, box_size));
            if let Some(scope) = paint.as_ref().and_then(|p| p.colour_scope()) {
                companion.scopes.insert(node_num, scope);
            }
            meta.navigation = navigation(row);
            if meta.has_gesture {
                meta.scale = paint.as_ref().and_then(|p| p.scale);
                let pixel_translation = paint.as_ref().is_none_or(|p| {
                    p.translate_percent.unwrap_or_default() == [0., 0.]
                        && p.translate_z.unwrap_or_default() == 0.
                });
                if pixel_translation {
                    meta.translation =
                        Some(paint.as_ref().and_then(|p| p.translate).unwrap_or_default());
                }
            }
            meta.object_fit = paint.as_ref().map_or(0, |p| p.object_fit);
            meta.glass_tint = paint.as_ref().and_then(|p| p.glass_tint);
            meta.tint = paint.as_ref().and_then(|p| tint(row, p));
            let colour = paint.as_ref().and_then(|p| p.placeholder);
            if carried || colour.is_some() {
                meta.preferences = preferences(row, colour);
            }
            if let Some(opacity) = paint.and_then(|p| p.opacity) {
                meta.opacity = opacity;
            }
            if let Some(ext) = reader.reader_extended(slot_id) {
                if let Some(scroll) = ext.scroll() {
                    meta.content_bottom = Some(scroll.overflow_bottom as f32 / 64.0);
                } else if let Some(edges) = ext.content_insets() {
                    companion.insets.insert(node_num, edges);
                }
            }
            use exact_scene::{flag, Kind};
            let active = flag::EDITABLE | flag::FOCUSABLE | flag::PRESSABLE | flag::SCROLLS;
            if SPARSE
                && Kind::of(item.node.kind) == Some(Kind::Box)
                && item.node.flags & active == 0
                && meta == plain
            {
                return None;
            }
            let handle = meta.height_drag.then_some(slot_id);
            // The declaration only selects a candidate. Per-row data and
            // inherited style must agree before the two nodes can share it.
            let shared = if let Some((_, site)) = site_info.filter(|_| repeated) {
                match last.get(&site.declaration) {
                    Some(previous) if **previous == meta => previous.clone(),
                    _ => {
                        let value = Arc::new(meta);
                        last.insert(site.declaration, value.clone());
                        value
                    }
                }
            } else {
                Arc::new(meta)
            };
            companion.nodes.insert(node_num, shared);
            handle
        };
        for item in self.view.last.iter().flat_map(|p| p.tables.items.iter()) {
            // Finding a height owner opens its own reader after the row borrow ends.
            if let Some(owner) = raw_reader
                .with_resolved(item.node.node, |row| append(item, row))
                .flatten()
                .and_then(|slot| session.height_owner(slot))
                .and_then(|s| self.view.numbers.held(s))
            {
                sheets.push(owner);
            }
        }
        for owner in sheets {
            if let Some(meta) = companion.nodes.get_mut(&owner) {
                Arc::make_mut(meta).height_owner = true;
            }
        }
        companion
    }
}

#[cfg(test)]
#[path = "terminal_companion_tests.rs"]
mod tests;
