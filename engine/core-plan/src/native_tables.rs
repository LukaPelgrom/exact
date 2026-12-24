//! Optional native scene readers selected from property and style declarations.
use crate::sites::{node_bindings, BindingKey};
use exact_plan::{BindingKind, BindingsRow, EventKind, NodesId, NodesRow, Opcode, Plan, StrId};
use exact_schema::{NodeType, PropId};

/// Inspect the whole plan, including inactive branches (LLP 1263.003).
pub fn plan_uses_transfers(p: &Plan) -> bool {
    use EventKind::*;
    p.bindings.iter().any(|b| {
        b.kind == BindingKind::Prop && PropId::from_wire(b.id).is_some_and(transfer_property)
    }) || p.handlers.iter().any(|h| {
        matches!(
            h.event,
            Dragstart | Dragend | Dragenter | Dragover | Dragleave | Drop
        )
    })
}

pub fn transfer_property(prop: PropId) -> bool {
    use PropId::*;
    matches!(
        prop,
        Springload
            | Draggable
            | LiftInset
            | LiftRadius
            | LiftBackground
            | TransferText
            | TransferHtml
            | TransferPictures
            | TransferFiles
            | TransferNames
            | TransferType
            | TransferData
            | DropAccept
            | DropReject
    )
}

/// Ordinals of the lift background on a native DragOffer (LLP 1263.003).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u32)]
pub enum LiftBackground {
    #[default]
    Auto,
    Transparent,
    Background,
    Grouped,
    SecondaryGrouped,
    TertiaryGrouped,
}

impl LiftBackground {
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "auto" => Self::Auto,
            "transparent" => Self::Transparent,
            "-exact-background" => Self::Background,
            "-exact-grouped-background" => Self::Grouped,
            "-exact-secondary-grouped-background" => Self::SecondaryGrouped,
            "-exact-tertiary-grouped-background" => Self::TertiaryGrouped,
            _ => return None,
        })
    }
}

/// Asset paths must resolve inside the app bundle on every host.
pub fn bundled_tab_icon(src: &str) -> bool {
    src.starts_with("assets/")
        && src.ends_with(".png")
        && !src.split('/').any(|part| matches!(part, "" | "." | ".."))
}

/// Native fields accept a password or a keyboard from the scene table.
/// Live type changes use the field hint reader's fallback (LLP 1246.000).
pub fn unsupported_field_type<'a>(p: &'a Plan, b: &BindingsRow) -> Option<&'a str> {
    if !b.is_prop(crate::vocab::PropId::Type) {
        return None;
    }
    let word = p.str(StrId(crate::direct(&p.code_at(b.expr), Opcode::Str)?));
    (!word.eq_ignore_ascii_case("password")
        && !crate::catalog::KEYBOARDS
            .iter()
            .any(|k| k.eq_ignore_ascii_case(word)))
    .then_some(word)
}

/// The builder and mounted link resolve the same Settings command (LLP 1253.001).
pub fn appkit_settings_shortcut(keys: &str) -> bool {
    keys.split_whitespace().any(|token| {
        let Some((modifier, key)) = token.split_once('+') else {
            return false;
        };
        (key == "," || key.eq_ignore_ascii_case("comma"))
            && ["meta", "cmd", "command"]
                .iter()
                .any(|m| modifier.eq_ignore_ascii_case(m))
    })
}

/// The host labels unnamed windows separately from authored names.
pub fn appkit_window_name(target: &str) -> bool {
    !target.is_empty()
        && !target.starts_with('_')
        && !target
            .strip_prefix("window-")
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

pub fn literal_string(plan: &Plan, expr: exact_plan::Code) -> Option<&str> {
    let (body, _) = plan.read_code_at(expr);
    crate::direct(&body, Opcode::Str).map(|id| plan.str(StrId(id)))
}

/// Core opens a new window for these targets on every host that has windows.
pub fn new_window_target(target: &str) -> bool {
    target.eq_ignore_ascii_case("_blank") || target.starts_with("_exact_")
}

/// Whether an AppKit link can open a window.
pub fn plan_uses_window_links(plan: &Plan) -> bool {
    window_links(plan, true)
}

/// Android sends a press, so Core resolves the window target before root navigation.
pub fn plan_uses_android_window_links(plan: &Plan) -> bool {
    window_links(plan, false)
}

/// Whether a tap on a UIKit link can request a scene. Contract admits `navigate` only on
/// the navigation root. Core gives that handler every followed link before the link's target,
/// also in a shared component, whose declaration has no parent chain back to the root.
pub fn plan_uses_scene_links(plan: &Plan) -> bool {
    !view_root(plan).is_some_and(|root| crate::handles(plan, &root, EventKind::Navigate))
        && window_links(plan, false)
}

// Only internal links open app windows. A computed href or target can
// start opening windows after launch, so only rule out known literals here.
fn window_links(plan: &Plan, appkit: bool) -> bool {
    plan.nodes.iter().any(|node| {
        let mut internal = false;
        let mut target = None;
        let mut settings = false;
        for binding in node_bindings(plan, &node) {
            if binding.is_prop(PropId::Href) {
                internal = literal_string(plan, binding.expr)
                    .is_none_or(|url| url.starts_with('/') && !url.starts_with("//"));
            } else if binding.is_prop(PropId::Target) {
                target = Some(literal_string(plan, binding.expr).is_none_or(|value| {
                    new_window_target(value) || appkit && appkit_window_name(value)
                }));
            } else if appkit && binding.is_prop(PropId::AccessibilityKeyShortcuts) {
                settings = literal_string(plan, binding.expr).is_none_or(appkit_settings_shortcut);
            }
        }
        internal && target.unwrap_or(settings)
    })
}

pub fn plan_uses_menu_placement(plan: &Plan, token: &str) -> bool {
    plan.bindings.iter().any(|binding| {
        if !binding.is_prop(PropId::MenuPlacement) {
            return false;
        }
        let Some(value) = literal_string(plan, binding.expr) else {
            return true;
        };
        // A custom title can itself contain a placement token.
        let (before, after) = match value.split_once("menu(") {
            Some((head, title)) => (head, title.split_once(')').map_or("", |(_, tail)| tail)),
            None => (value, ""),
        };
        before
            .split_whitespace()
            .chain(after.split_whitespace())
            .any(|id| id == token)
    })
}

#[derive(Default)]
pub struct KeyListeners {
    pub any: bool,
    pub editor: bool,
    pub multiple: bool,
}

/// Preserve declaration identity for admission and host feature selection.
pub fn listeners(plan: &Plan, event: EventKind) -> impl Iterator<Item = (NodesId, NodesRow)> + '_ {
    (0..)
        .map(NodesId)
        .zip(plan.nodes.iter())
        .filter(move |(_, node)| crate::handles(plan, node, event))
}

pub fn key_listeners(plan: &Plan) -> KeyListeners {
    let mut keys = KeyListeners::default();
    for (_, node) in listeners(plan, EventKind::Key) {
        keys.editor |= node.node_type == NodeType::TextInput as u8;
        // Even one listener under a repeated template can have several instances.
        keys.multiple = keys.any
            || core::iter::successors(Some(node), |n| n.parent.map(|id| plan.node(id)))
                .any(|n| n.arm.is_some());
        keys.any = true;
        if keys.editor && keys.multiple {
            break;
        }
    }
    keys
}

/// Whether the host needs a changed width or height that leaves every layout box as it was.
/// An SVG rectangle is drawn at both. A dataset can hold a gesture that targets a height.
pub(crate) fn tracks_dimension(p: &Plan, b: &BindingsRow, at: crate::Mounted<'_>) -> bool {
    use exact_schema::StyleId::{Height, Width};
    let rectangle = cfg!(any(not(exact_core_product), exact_vectors))
        && at.node.node_type == NodeType::SvgRect as u8;
    (b.is_style(Width) && rectangle)
        || (b.is_style(Height) && (rectangle || *at.datasets.get_or_init(|| has_datasets(p))))
}

fn has_datasets(p: &Plan) -> bool {
    #[cfg(test)]
    DATASET_SCANS.with(|n| n.set(n.get() + 1));
    p.bindings.iter().any(|b| b.is_prop(PropId::Dataset))
}

#[cfg(test)]
std::thread_local! {
    pub(crate) static DATASET_SCANS: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

pub fn bound_vector_metrics(plan: &Plan) -> bool {
    use crate::paint_field::{field, PaintField};
    plan.bindings.iter().any(|b| {
        b.kind == BindingKind::Style
            && exact_schema::StyleId::from_bit(b.id.into()).is_some_and(|id| {
                matches!(field::<true>(id.name()), Some(PaintField::VectorMetric(_)))
            })
            && crate::literal_value(plan, &b).is_none()
    })
}

pub fn uses_field_length(plan: &Plan) -> bool {
    node_has(plan, NodeType::TextInput, PropId::Maxlength)
}

pub fn node_has(plan: &Plan, kind: NodeType, prop: PropId) -> bool {
    plan.nodes.iter().any(|n| {
        n.node_type == kind as u8
            && node_bindings(plan, &n).any(|b| {
                b.kind == BindingKind::Prop
                    && PropId::from_wire(b.id) == Some(prop)
                    && (prop != PropId::Markup || literal_string(plan, b.expr) != Some("none"))
                    && (prop != PropId::Multiple
                        || plan.read_code_at(b.expr).0.as_ref()
                            != [Opcode::Bool as u8, 0, Opcode::Return as u8])
            })
    })
}

/// The ordered list keys of a mounted node. The frame address also contains
/// position, branch and component indices, which are local to each declaration.
#[cfg(all(exact_native, exact_invokers))]
pub fn invocation_scope(
    core: &exact_core::CoreSession,
    slot: exact_core::SlotId,
) -> alloc::vec::Vec<&str> {
    use exact_core::keyed::Scalar::Utf8;
    let Some(Utf8(address)) = core.repeated_row(slot).and_then(|row| row.key(0)) else {
        return alloc::vec::Vec::new();
    };
    exact_core_regions::template::occurrences(address)
        .filter(|key| key.contains(':'))
        .collect()
}

#[cfg(exact_invokers)]
pub fn uses_invokers(plan: &Plan) -> bool {
    plan.bindings.iter().any(|b| {
        b.is_prop(PropId::Commandfor)
            || b.is_prop(PropId::Popovertarget)
            || (cfg!(any(not(exact_core_product), exact_interest))
                && b.is_prop(PropId::Interestfor))
    })
}

/// Single source of truth for UIKit popover presentation semantics (`P11`), shared
/// between `engine/core-engine` (`Dialogs::entry`/`publish`) and `apple/tool` (`admit_ios_plan`).
#[inline]
pub fn is_alertdialog_role(role: &str) -> bool {
    role == "alertdialog"
}

#[inline]
pub fn is_popover_command(cmd: &str) -> bool {
    cmd.to_ascii_lowercase().ends_with("-popover")
}

#[inline]
pub fn is_popover_hide_action(action: &str) -> bool {
    action.eq_ignore_ascii_case("hide")
}

pub fn uikit_panel_role(role: &str) -> bool {
    matches!(role, "dialog" | "group" | "generic")
}

pub fn uikit_panel_mode(mode: &str) -> bool {
    matches!(mode, "auto" | "manual")
}

pub struct PanelCommand<'a> {
    pub target: &'a str,
    pub source: Option<&'a str>,
    pub opens: bool,
}

/// Collect literal modal targets for source checks or panel calls for UIKit admission.
/// A jump into an argument list means the last arm alone cannot prove its value.
pub fn panel_commands(
    plan: &Plan,
    #[cfg(not(exact_core_product))] modals: bool,
) -> Option<alloc::vec::Vec<PanelCommand<'_>>> {
    let mut commands = alloc::vec::Vec::new();
    let candidate = |name: &str| matches!(name, "showPopover" | "hidePopover");
    #[cfg(not(exact_core_product))]
    let candidate = |s: &str| (modals && s == "showModal") || (!modals && candidate(s));
    if !plan.strings.iter().any(candidate) {
        return Some(commands);
    }
    for row in plan.actions.iter() {
        let mut joins = alloc::collections::BTreeSet::new();
        let mut args = [None; 2];
        for ins in exact_plan::bytecode::instructions_of(plan.code_at(row.body)) {
            let ins = ins.ok()?;
            if joins.remove(&ins.pc) {
                args = [None; 2];
            }
            let word = || plan.str(StrId(ins.args[0] as u32));
            match ins.op {
                Opcode::Str | Opcode::None => {
                    args = [args[1], (ins.op == Opcode::Str).then(word)];
                    continue;
                }
                Opcode::Jump | Opcode::JumpIfFalse | Opcode::JumpIfNone => {
                    joins.insert(ins.args[0] as usize);
                }
                Opcode::Command if candidate(word()) => {
                    #[cfg(not(exact_core_product))]
                    if modals && args[1].is_none() {
                        continue;
                    }
                    let opens = word() == "showPopover";
                    let (target, source) = match (opens, ins.args[1]) {
                        (true, 2) => (args[0]?, args[1]),
                        (false, 1) => (args[1]?, None),
                        _ => return None,
                    };
                    commands.push(PanelCommand {
                        target,
                        source,
                        opens,
                    });
                }
                _ => {}
            }
            args = [None; 2];
        }
    }
    Some(commands)
}

#[inline]
pub fn uikit_refuses_popover_root(has_popover: bool, is_alertdialog: bool) -> bool {
    has_popover && !is_alertdialog
}

#[inline]
pub fn uikit_admits_popover_close(
    has_commandfor: bool,
    action_is_hide: bool,
    target_is_alertdialog_popover: bool,
) -> bool {
    !has_commandfor && action_is_hide && target_is_alertdialog_popover
}

#[cfg(exact_native)]
const FIELD: u8 = 1;
#[cfg(exact_native)]
const VIEWPORT: u8 = 2;
#[cfg(all(exact_native, exact_scene_admission))]
const TITLE: u8 = 4;
const EFFECT: u8 = 8;
#[cfg(exact_native)]
const DIALOG: u8 = 16;
#[cfg(exact_native)]
const DIALOG_PART: u8 = 32;
const SNAP: u8 = 64;
#[cfg(not(exact_core_no_std))]
const PRESENTATION: u8 = 128;

fn view_root(plan: &Plan) -> Option<NodesRow> {
    plan.nodes.iter().find(|node| {
        node.parent.is_none() && node.arm.is_none() && node.surface.is_none() && node.order == 0
    })
}

/// Before the first scene, only a literal on the unconditional root can request cover.
pub fn opening_viewport_cover(plan: &Plan) -> bool {
    view_root(plan).is_some_and(|root| {
        node_bindings(plan, &root).any(|b| {
            b.is_prop(PropId::ViewportFit)
                && crate::literal_value(plan, &b).is_some_and(|v| v.as_str() == Some("cover"))
        })
    })
}

/// A hostless native scene run can explicitly request the iOS column.
pub(crate) fn uikit_scene(host: crate::AdmissionHost, column: Option<crate::StyleColumn>) -> bool {
    host == crate::AdmissionHost::UIKit
        || (cfg!(exact_native)
            && host == crate::AdmissionHost::Portable
            && column == Some(crate::StyleColumn::Ios))
}

pub(crate) fn handlers(plan: &Plan, selection: bool) -> u8 {
    #[cfg(not(exact_core_no_std))]
    if crate::presentation::hears_pan(plan) || (selection && crate::uses_selection_group(plan)) {
        return PRESENTATION;
    }
    let _ = (plan, selection);
    0
}

pub fn needs_sheet_headers(plan: &Plan) -> bool {
    !crate::tags::sheet_headers(plan).is_empty()
}

pub fn uses_scroll_snap(plan: &Plan) -> bool {
    selection_for_native(plan, false) & SNAP != 0
}

pub fn selection(plan: &Plan) -> u8 {
    if cfg!(exact_native) {
        selection_for_native(plan, cfg!(exact_scene_admission))
    } else {
        0
    }
}

/// Computes the `NativeTables` bitmask required when compiling `plan` for a target archive
/// with `exact_native` (and optionally `exact_scene_admission` when `scene_admission == true`),
/// independent of whether the build tool itself was compiled with `--cfg exact_native`.
pub fn selection_for_native(plan: &Plan, scene_admission: bool) -> u8 {
    plan.bindings.iter().fold(handlers(plan, true), |mask, b| {
        mask | binding_for(&b, |id| {
            crate::support::native_reader_for(id, scene_admission)
        })
    })
}

#[cfg(exact_native)]
pub(crate) fn binding(b: &BindingsRow) -> u8 {
    binding_for(b, crate::support::native_reader)
}

fn binding_for(b: &BindingsRow, reader: impl FnOnce(u16) -> u8) -> u8 {
    #[cfg(not(exact_core_no_std))]
    if crate::presentation::resolves_policy(b) || crate::presentation::grouped_row(b) {
        return PRESENTATION;
    }
    use exact_schema::StyleId;
    match b.kind {
        BindingKind::Prop => reader(b.id),
        BindingKind::Style
            if b.id == StyleId::Opacity as u16 || b.id == StyleId::PointerEvents as u16 =>
        {
            EFFECT
        }
        BindingKind::Style
            if b.id == StyleId::ScrollSnapType as u16
                || b.id == StyleId::ScrollSnapAlign as u16
                || b.id == StyleId::ScrollSnapStop as u16 =>
        {
            SNAP
        }
        _ => 0,
    }
}

// Derive link selection and admission from the same reader list. A selected
// bit cannot admit a decoded plan if the host removed its reader.
macro_rules! native_readers {
    (
        features { $( $feature:literal => [$($flag:ident),+], )* }
        $( $(#[$attr:meta])* $field:ident: $ty:ty = $bit:ident => $reader:path; )*
    ) => {
        #[derive(Clone, Copy)]
        pub struct NativeTables {
            $($(
                #[cfg(feature = $feature)]
                pub(crate) $flag: bool,
            )+)*
            mask: u8,
            pub(crate) sheet_headers: Option<crate::tags::PrepareHeaders>,
            pub(crate) style_snapshot: bool,
            pub(crate) preview: bool,
            pub selectable_paragraphs: bool,
            /// Transitions can link the presentation reader without the UIKit interaction.
            pub selection_groups: bool,
            #[cfg(any(not(exact_core_product), not(exact_native), target_os = "linux"))]
            pub(crate) host: Option<crate::AdmissionHost>,
            #[cfg(exact_native)]
            check: Option<fn(&Plan, crate::AdmissionHost, &mut crate::Admission)>,
            $(
                #[cfg(exact_native)]
                $(#[$attr])*
                pub $field: Option<$ty>,
            )*
        }

        impl NativeTables {
            pub const fn select<const MASK: u8>() -> Self {
                Self {
                    $($(
                        #[cfg(feature = $feature)]
                        $flag: false,
                    )+)*
                    mask: MASK,
                    sheet_headers: None,
                    style_snapshot: false,
                    preview: false,
                    selectable_paragraphs: false,
                    selection_groups: false,
                    #[cfg(any(not(exact_core_product), not(exact_native), target_os = "linux"))]
                    host: None,
                    #[cfg(exact_native)]
                    check: if MASK & (FIELD | VIEWPORT | DIALOG | DIALOG_PART) != 0 {
                        Some(rows::check::<MASK, { cfg!(exact_invokers) }>)
                    } else {
                        None
                    },
                    $(
                        #[cfg(exact_native)]
                        $(#[$attr])*
                        $field: if MASK & $bit != 0 { Some($reader) } else { None },
                    )*
                }
            }

            pub const fn mask(self) -> u8 {
                #[cfg(not(exact_native))]
                return self.mask;
                #[cfg(exact_native)]
                {
                    let mut installed = 0;
                    $(
                        $(#[$attr])*
                        if self.$field.is_some() {
                            installed |= $bit;
                        }
                    )*
                    self.mask & installed
                }
            }
        }
    };
}

native_readers! {
    features {
        "desktop-audio" => [desktop_audio, desktop_video, media_time, media_seek, media_volume, media_rate],
        "text-export" => [text_export],
        "range-text" => [range_text],
        "scroll-spacing" => [scroll_spacing],
        "web-links" => [web_links],
        "before-unload" => [before_unload],
        "gtk-live" => [live_delivery],
    }
    field: rows::Field = FIELD => rows::field;
    viewport: rows::Viewport = VIEWPORT => rows::viewport;
    #[cfg(exact_scene_admission)]
    title: rows::Reader = TITLE => rows::title;
    effect: rows::Effect = EFFECT => rows::effect;
    dialog: rows::Dialog = DIALOG => rows::dialog;
    dialog_part: rows::Part = DIALOG_PART => rows::part;
    snap: rows::Snap = SNAP => rows::snap;
    presentation: fn(&Plan, Option<crate::StyleLink>) -> crate::presentation::Policies
        = PRESENTATION => crate::presentation::resolve_with;
}

impl NativeTables {
    pub const DYNAMIC: Self = Self::select::<{ u8::MAX }>()
        .with_selection(true, true)
        .with_sheet_headers();

    /// The hostless style reader observes authored values through DevStyleSnapshot.
    pub const STYLE_SNAPSHOT: Self = Self {
        style_snapshot: true,
        ..Self::DYNAMIC
    };

    /// A portable development session records commands without a presenter.
    pub const PREVIEW: Self = Self {
        preview: true,
        ..Self::DYNAMIC
    };

    pub const fn with_sheet_headers(mut self) -> Self {
        self.sheet_headers = Some(crate::tags::prepare_headers);
        self
    }

    pub const fn with_selection(mut self, paragraphs: bool, groups: bool) -> Self {
        self.selectable_paragraphs = paragraphs;
        self.selection_groups = groups;
        self
    }

    pub(super) fn portable_metadata(&self, key: &str) -> bool {
        match key {
            #[cfg(feature = "desktop-audio")]
            "handlers.event.ended" | "handlers.event.error" => self.desktop_audio,
            #[cfg(feature = "desktop-audio")]
            "command.fastSeek" => self.media_seek,
            #[cfg(feature = "desktop-audio")]
            "handlers.event.ratechange" => self.media_rate,
            #[cfg(feature = "desktop-audio")]
            "handlers.event.timeupdate" | "handlers.event.durationchange" => self.media_time,
            #[cfg(feature = "before-unload")]
            "handlers.event.beforeunload" => self.before_unload,
            #[cfg(feature = "range-text")]
            "command.setRangeText" => self.range_text,
            #[cfg(feature = "text-export")]
            "command.saveFile.text" => self.text_export,
            #[cfg(feature = "web-links")]
            "command.openURL" => self.web_links,
            _ => false,
        }
    }

    /// A portable listener for the audio element's source and pause state.
    #[cfg(feature = "desktop-audio")]
    pub const DESKTOP_AUDIO: Self = Self {
        desktop_audio: true,
        ..Self::select::<0>()
    };

    /// A desktop media presenter that also paints decoded video frames.
    #[cfg(feature = "desktop-audio")]
    pub const DESKTOP_VIDEO: Self = Self {
        desktop_video: true,
        ..Self::DESKTOP_AUDIO
    };

    /// The presenter supplies position and duration for the active load.
    #[cfg(feature = "desktop-audio")]
    pub const fn with_media_time(mut self, enabled: bool) -> Self {
        self.media_time = enabled && self.desktop_audio;
        self.media_seek &= self.media_time;
        self
    }

    /// The timed presenter accepts fastSeek on the current media element.
    #[cfg(feature = "desktop-audio")]
    pub const fn with_media_seek(mut self, enabled: bool) -> Self {
        self.media_seek = enabled && self.media_time;
        self
    }

    /// The presenter applies volume and muted to its own decoder.
    #[cfg(feature = "desktop-audio")]
    pub const fn with_media_volume(mut self, enabled: bool) -> Self {
        self.media_volume = enabled && self.desktop_audio;
        self
    }

    /// The presenter applies playbackRate without replacing the current load.
    #[cfg(feature = "desktop-audio")]
    pub const fn with_media_rate(mut self, enabled: bool) -> Self {
        self.media_rate = enabled && self.desktop_audio;
        self
    }

    #[cfg(feature = "desktop-audio")]
    pub(crate) fn media_target_error(&self, event: EventKind) -> Option<&'static str> {
        use EventKind::*;
        match event {
            Ended => Some("handlers.ended-target"),
            Timeupdate | Durationchange if self.media_time => Some("handlers.media-time-target"),
            Ratechange if self.media_rate => Some("handlers.media-rate-target"),
            _ => None,
        }
    }

    /// A picker for one text snapshot. This never admits a file source.
    #[cfg(feature = "text-export")]
    pub const fn with_text_export(mut self) -> Self {
        self.text_export = true;
        self
    }

    #[cfg(feature = "range-text")]
    pub const fn with_range_text(mut self) -> Self {
        self.range_text = true;
        self
    }

    /// A portable scroller that reads each area's margins and its own padding.
    #[cfg(feature = "scroll-spacing")]
    pub const fn with_scroll_spacing(mut self) -> Self {
        self.scroll_spacing = true;
        self
    }

    /// A portable presenter that hands web addresses to the person's browser.
    #[cfg(feature = "web-links")]
    pub const fn with_web_links(mut self) -> Self {
        self.web_links = true;
        self
    }

    #[cfg(feature = "before-unload")]
    pub const fn with_before_unload(mut self) -> Self {
        self.before_unload = true;
        self
    }

    /// The desktop resolves scroll spacing on the same computed boxes as native hosts.
    pub const GTK: Self = Self {
        #[cfg(any(not(exact_core_product), not(exact_native), target_os = "linux"))]
        host: Some(crate::AdmissionHost::Gtk),
        ..Self::select::<{ u8::MAX }>()
    };

    /// Only a GTK presenter with a signed update store can check for a replacement.
    #[cfg(feature = "gtk-live")]
    pub const GTK_LIVE: Self = Self {
        live_delivery: true,
        ..Self::GTK
    };

    /// The test runner can admit a native scene without installing a presenter.
    #[cfg(any(not(exact_native), not(exact_core_product)))]
    pub const UIKIT_TEST: Self = Self {
        host: Some(crate::AdmissionHost::UIKit),
        ..Self::DYNAMIC
    };

    #[cfg(exact_native)]
    pub(crate) fn admit(
        self,
        plan: &Plan,
        sheet_host: crate::AdmissionHost,
        admission: &mut crate::Admission,
    ) {
        if let Some(check) = self.check {
            check(plan, sheet_host, admission);
        }
    }
}

#[cfg(not(exact_core_no_std))]
/// Shared dialog and route encoding for the host's sheet grabber.
pub fn grabber(value: &str) -> Option<u32> {
    match value {
        "auto" => Some(0),
        "visible" => Some(1),
        "hidden" => Some(2),
        _ => None,
    }
}

pub(crate) fn sheet_dialog(plan: &Plan, node: &NodesRow) -> bool {
    use crate::vocab::PropId;
    crate::sites::dialog_block(plan, node)
        && !node_bindings(plan, node).any(|b| {
            if b.kind != BindingKind::Prop {
                return false;
            }
            match PropId::from_wire(b.id) {
                Some(PropId::Popover) => true,
                Some(PropId::AccessibilityRole) => {
                    crate::code::binding_closed_values(plan, &b, |v| {
                        (!is_alertdialog_role(v.as_str()?)).then_some(())
                    })
                    .is_none()
                }
                _ => false,
            }
        })
}

/// Native tables check their own sheet bindings. Source checks also validate literal targets.
#[cfg(not(any(exact_core_no_std, all(exact_native, exact_core_product))))]
pub(crate) fn check_dialog_bindings(
    plan: &Plan,
    sheet_host: crate::AdmissionHost,
    admission: &mut crate::Admission,
    _site: &mut impl FnMut(crate::AdmissionSite, &str),
) {
    #[cfg(not(exact_native))]
    if admission.used.contains_key("prop.navigationDetent")
        || admission.used.contains_key("prop.navigationGrabber")
    {
        for node in plan.nodes.iter() {
            for binding in node_bindings(plan, &node).filter(|b| b.kind == BindingKind::Prop) {
                check_sheet(plan, &node, &binding, sheet_host, admission);
            }
        }
    }
    #[cfg(not(exact_core_product))]
    if supports_sheets(sheet_host) && admission.used.contains_key("prop.popover") {
        use crate::sites::{dialog_block, literal_text};
        let Some(calls) = panel_commands(plan, true).filter(|c| !c.is_empty()) else {
            return;
        };
        let names: alloc::collections::BTreeSet<_> = calls.iter().map(|c| c.target).collect();
        for (index, node) in plan.nodes.iter().enumerate() {
            let ordinary = |b: BindingsRow| {
                !b.is_prop(PropId::AccessibilityRole)
                    || crate::code::word_domain::<true>(plan, &b, |s| !is_alertdialog_role(s))
            };
            if literal_text(plan, &node, PropId::Id).is_some_and(|id| names.contains(id))
                && !dialog_block(plan, &node)
                && node_bindings(plan, &node).all(ordinary)
                && node_bindings(plan, &node).any(|b| b.is_prop(PropId::Popover))
            {
                let key = "command.showModal.target";
                admission.count_str(key, 1, false);
                _site(crate::AdmissionSite::Node(NodesId(index as u32)), key);
            }
        }
    }
}

#[cfg(not(exact_core_no_std))]
fn supports_sheets(host: crate::AdmissionHost) -> bool {
    use crate::AdmissionHost::*;
    matches!(host, UIKit | AppKit | AndroidCanvas)
}

#[cfg(not(exact_core_no_std))]
fn adaptive_panel(plan: &Plan, node: &NodesRow) -> bool {
    use crate::sites::{dialog_block, literal_text};
    let prop = |key| literal_text(plan, node, key);
    node.node_type == NodeType::View as u8
        && !dialog_block(plan, node)
        && prop(PropId::Id).is_some_and(|s| !s.is_empty())
        && prop(PropId::Popover).is_some_and(uikit_panel_mode)
        && prop(PropId::NavigationDetent)
            .is_some_and(|s| !s.trim().is_empty() && !s.contains("fit-content"))
        && node_bindings(plan, node).all(|b| {
            !b.is_prop(PropId::AccessibilityRole)
                || crate::code::word_domain::<true>(plan, &b, uikit_panel_role)
        })
}

#[cfg(not(exact_core_no_std))]
fn check_sheet(
    plan: &Plan,
    node: &NodesRow,
    binding: &BindingsRow,
    sheet_host: crate::AdmissionHost,
    admission: &mut crate::Admission,
) {
    use exact_schema::PropId;
    let valid: fn(&str) -> bool = match PropId::from_wire(binding.id) {
        Some(PropId::NavigationDetent) => |s| exact_schema::detents::validate(s).is_ok(),
        Some(PropId::NavigationGrabber) => |s| grabber(s).is_some(),
        _ => return,
    };
    use crate::AdmissionHost::{Portable, UIKit};
    use exact_plan::RoutePresentation::{ModalOnCompact, Sheet};
    // A portable document keeps its popover and validates the optional sheet metadata.
    let panel = sheet_host == UIKit || (!cfg!(exact_native) && sheet_host == Portable);
    let dialog = supports_sheets(sheet_host) && sheet_dialog(plan, node)
        || panel && adaptive_panel(plan, node);
    let routed = binding.id == PropId::NavigationGrabber as u16
        && !crate::sites::dialog_block(plan, node)
        && node_bindings(plan, node).any(|b| b.is_prop(PropId::NavigationKey))
        && plan
            .routes
            .iter()
            .any(|r| matches!(r.presentation, Sheet | ModalOnCompact));
    if !dialog && !routed {
        let key = crate::binding_name(binding);
        *admission.missing.entry(key).or_default() += 1;
    } else if crate::code::binding_closed_values(plan, binding, |v| {
        valid(v.as_str()?).then_some(())
    })
    .is_none()
    {
        admission.count(format!("value.{}", crate::binding_name(binding)), 1, false);
    }
}

/// Command IDs resolve across mounted views by lowest node number. Inline runs
/// cannot be command targets and are outside the core's admitted tree.
#[cfg(exact_native)]
#[doc(hidden)]
#[derive(Default)]
pub struct CommandTargets(std::collections::BTreeMap<String, u32>);

#[cfg(exact_native)]
impl CommandTargets {
    pub fn record(&mut self, id: String, node: u32) {
        self.0
            .entry(id)
            .and_modify(|first| *first = (*first).min(node))
            .or_insert(node);
    }

    pub fn resolve(&self, id: &str) -> Option<u32> {
        self.0.get(id).copied()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[cfg(exact_native)]
mod rows;

/// Resolve scroll spacing for both reveal and snap, in 1/64 points.
/// Percentages use the settled scrollport, before native insets.
pub fn scroll_edges(
    core: &exact_core::CoreSession,
    slot: exact_core::SlotId,
    margin: bool,
) -> [i32; 4] {
    use exact_core::style_ir::StylePropId as P;
    let Some(style) = core.computed_style(slot) else {
        return [0; 4];
    };
    if margin {
        return style.scroll_margins();
    }
    let mut edges = [0; 4];
    let mut port = None;
    for (i, prop) in P::SCROLL_PADDING.into_iter().enumerate() {
        let Some(value) = style.extension(prop) else {
            continue;
        };
        let Some(port) = port.get_or_insert_with(|| core.scroll_port(slot)) else {
            continue;
        };
        let basis = if i % 2 == 0 { port.height } else { port.width };
        let units = crate::vocab::f64_round(f64::from(basis * 64.)) as i32;
        if let Ok(Some(length)) = value.length(units) {
            edges[i] = length.max(0);
        }
    }
    edges
}

/// Sizing always requires a textarea. Selection also accepts single-line editors
/// when the product links field events.
pub(super) fn editor(plan: &Plan, node: &NodesRow, single_line: bool) -> bool {
    node.node_type == NodeType::TextInput as u8
        && (single_line
            || crate::sites::literal_text(plan, node, PropId::SemanticTag) == Some("textarea"))
}

/// Whether `node_type` is a `<scroll>` or `<list>` node eligible for pull-to-refresh.
pub fn is_refresh_owner(node_type: u8) -> bool {
    node_type == NodeType::ScrollView as u8 || node_type == NodeType::List as u8
}

/// Whether `node` binds a non-`None` `refreshing=` prop.
pub fn node_binds_refreshing(p: &Plan, node: &NodesRow) -> bool {
    node.bindings.iter().any(|id| binding_is_refreshing(p, id))
}

pub fn binding_is_refreshing(p: &Plan, id: exact_plan::BindingsId) -> bool {
    let b = p.binding(id);
    b.is_prop(crate::vocab::PropId::Refreshing)
        && p.code_at(b.expr) != [Opcode::None as u8, Opcode::Return as u8]
}

/// Contract lowers audio to a video leaf with a fixed semantic tag (LLP 1042).
pub fn is_audio(plan: &Plan, node: &NodesRow) -> bool {
    node.node_type == crate::vocab::NodeType::Video as u8
        && crate::sites::literal_text(plan, node, crate::vocab::PropId::SemanticTag)
            == Some("audio")
}

pub fn uses_audio(plan: &Plan) -> bool {
    plan.nodes.iter().any(|node| is_audio(plan, &node))
}

#[cfg(feature = "desktop-audio")]
pub(crate) fn desktop_media(plan: &Plan, n: &NodesRow, tables: &NativeTables) -> bool {
    use crate::vocab::PropId::*;
    use EventKind::*;
    (tables.desktop_video || is_audio(plan, n))
        && node_bindings(plan, &n).all(|b| {
            b.kind != BindingKind::Prop
                || match crate::vocab::PropId::from_wire(b.id) {
                    Some(SemanticTag | Src | Paused | Id | TestId) => true,
                    Some(Volume | Muted) => tables.media_volume,
                    Some(PlaybackRate) => tables.media_rate,
                    _ => false,
                }
        })
        && n.handlers.iter().all(|id| match plan.handler(id).event {
            Error => true,
            event => tables.media_target_error(event).is_some(),
        })
}

/// A carried column alone cannot configure the native player (LLP 1258.003 D4).
#[cfg(not(exact_core_product))]
pub(crate) fn check_video(
    plan: &Plan,
    node: NodesId,
    host: crate::AdmissionHost,
    admission: &mut crate::Admission,
    site: &mut impl FnMut(crate::AdmissionSite, &str),
) {
    use crate::AdmissionHost::{AndroidCanvas, AppKit, UIKit};
    use PropId::*;
    if !matches!(host, UIKit | AppKit | AndroidCanvas) {
        return;
    }
    for id in plan.node(node).bindings.iter() {
        let b = plan.binding(id);
        if b.kind != BindingKind::Prop {
            continue;
        }
        match PropId::from_wire(b.id) {
            Some(Disablepictureinpicture)
                if matches!(host, UIKit | AppKit)
                    && crate::literal_value(plan, &b) == Some(exact_plan::Value::Bool(true)) =>
            {
                continue;
            }
            Some(
                Poster
                | Preload
                | Crossorigin
                | Controlslist
                | Disableremoteplayback
                | Disablepictureinpicture
                | PreservesPitch
                | PlaybackVisibilityThreshold
                | PreferredPeakBitRate
                | PreferredForwardBufferDuration
                | AutomaticallyWaitsToMinimizeStalling
                | RequiresLinearPlayback
                | ShowsTimecodes
                | AllowsVideoFrameAnalysis
                | ExitsFullScreenWhenPlaybackEnds
                | CanStartPictureInPictureAutomaticallyFromInline
                | PreventsDisplaySleepDuringVideoPlayback,
            ) => {
                let key = crate::ordinal("video", crate::catalog::PROPS, b.id);
                site(crate::AdmissionSite::NodeBinding(node, id), &key);
                admission.count(key, 1, false);
            }
            _ => {}
        }
    }
}

/// Target checks and prebuilt hosts explain the same player restriction.
#[cfg(not(exact_core_product))]
pub fn video_repair(key: &str, host: &str) -> Option<alloc::string::String> {
    let name = key.strip_prefix("video.")?;
    Some(
        if name == "disablepictureinpicture" && matches!(host, "ios" | "macos") {
            "Remove `disablepictureinpicture` or set it to `true`. The player always disables picture in picture.".into()
        } else {
            alloc::format!("Remove `{name}` from the video.")
        },
    )
}

pub fn requests_playback_controls(plan: &Plan, binding: &BindingsRow) -> bool {
    binding.is_prop(crate::vocab::PropId::Controls)
        && crate::literal_value(plan, binding) != Some(exact_plan::Value::Bool(false))
}

/// Only a per-app UIKit archive can carry the foreground player.
pub fn foreground_audio(plan: &Plan, node: &NodesRow) -> bool {
    use crate::vocab::PropId::*;
    cfg!(any(exact_audio, not(target_os = "ios")))
        && node.handlers.is_empty()
        && node_bindings(plan, node).all(|b| {
            b.kind != BindingKind::Prop
                || match crate::vocab::PropId::from_wire(b.id) {
                    Some(
                        SemanticTag | Src | Paused | Autoplay | Loop | Muted | Volume
                        | PlaybackRate | Id | TestId | AccessibilityLabel,
                    ) => true,
                    Some(Controls) => !requests_playback_controls(plan, &b),
                    _ => false,
                }
        })
}

/// A rectangular workspace page (LLP 1115.002). A scroll keeps the button-list
/// projection. A table has a fixed header and one keyed row template.
#[cfg(any(not(exact_core_product), exact_core_dynamic, exact_mac_table))]
#[derive(Default)]
pub struct WorkspaceTable {
    pub columns: alloc::vec::Vec<alloc::string::String>,
    button: Option<NodesId>,
}

#[cfg(any(not(exact_core_product), exact_core_dynamic, exact_mac_table))]
impl WorkspaceTable {
    pub fn unsupported_type_select(&self, p: &Plan, enabled: bool) -> Option<NodesId> {
        p.nodes.iter().enumerate().find_map(|(i, node)| {
            let id = NodesId(i as u32);
            ((!enabled || Some(id) != self.button)
                && node_bindings(p, &node).any(|b| b.is_prop(PropId::TypeSelect)))
            .then_some(id)
        })
    }

    pub fn unsupported_double_click(&self, p: &Plan, enabled: bool) -> Option<NodesId> {
        listeners(p, EventKind::Dblclick)
            .find(|(id, _)| !enabled || Some(*id) != self.button)
            .map(|(id, _)| id)
    }
}

#[cfg(any(not(exact_core_product), exact_core_dynamic, exact_mac_table))]
pub fn workspace_table(
    p: &Plan,
    table: NodesId,
) -> Result<WorkspaceTable, (NodesId, &'static str)> {
    use crate::sites::{enclosing_row, literal_text};
    use alloc::vec::Vec;
    let root = p.node(table);
    if root.node_type == NodeType::ScrollView as u8 {
        return Ok(WorkspaceTable::default());
    }
    let tag = |id| literal_text(p, &p.node(id), PropId::SemanticTag);
    let mut children = alloc::vec![Vec::new(); p.nodes.len()];
    for (index, node) in p.nodes.iter().enumerate() {
        if let Some(parent) = enclosing_row(p, &node) {
            children[parent.0 as usize].push(NodesId(index as u32));
        }
    }
    for siblings in &mut children {
        siblings.sort_by_key(|&id| p.node(id).order);
    }
    let children = |parent: NodesId| children[parent.0 as usize].as_slice();
    let Some(scroll) = root
        .parent
        .filter(|&id| p.node(id).node_type == NodeType::ScrollView as u8)
    else {
        return Err((table, "name a scroll or a table directly inside a scroll"));
    };
    if tag(table) != Some("table") || children(scroll) != [table] {
        return Err((table, "give the workspace table its own scroll"));
    }
    let &[head, body] = children(table) else {
        return Err((table, "supply one thead and one tbody"));
    };
    let &[header] = children(head) else {
        return Err((head, "supply one header row in thead"));
    };
    let &[row] = children(body) else {
        return Err((body, "supply one keyed row template in tbody"));
    };
    if tag(head) != Some("thead")
        || tag(body) != Some("tbody")
        || tag(header) != Some("tr")
        || tag(row) != Some("tr")
        || [table, head, body, header, row]
            .iter()
            .any(|&id| crate::has_press_action(p, &p.node(id)))
        || [head, body, header]
            .iter()
            .any(|&id| p.node(id).arm != root.arm)
        || !p.node(row).arm.is_some_and(|a| {
            let region = p.region(p.arm(a).region);
            region.kind == exact_plan::RegionKind::Each
                && region.parent == Some(body)
                && region.key.len != 0
        })
    {
        return Err((
            table,
            "use a fixed thead and a keyed for directly inside tbody",
        ));
    }
    let headers = children(header);
    let cells = children(row);
    if headers.is_empty() || cells.len() != headers.len() {
        return Err((row, "give each header one matching body cell"));
    }
    let mut button = None;
    let mut buttons = |cell, body| {
        let mut count = 0;
        let mut pending = children(cell).to_vec();
        while let Some(child) = pending.pop() {
            let node = p.node(child);
            if crate::has_press_action(p, &node) {
                if node.parent != Some(cell) || !crate::sites::press_handler(p, &node) {
                    return Err((child, "put each button directly inside its cell"));
                }
                if body
                    && (crate::sites::button(p, &node)
                        || node.node_type == NodeType::Pressable as u8
                            && !node_bindings(p, &node).any(|b| b.is_prop(PropId::Href)))
                {
                    button = Some(child);
                }
                count += 1;
            }
            pending.extend_from_slice(children(child));
        }
        Ok(count)
    };
    let mut ids = Vec::new();
    let mut actions = 0;
    for (&th, &td) in headers.iter().zip(cells) {
        for (id, parent, kind) in [(th, header, "th"), (td, row, "td")] {
            let cell = p.node(id);
            if cell.parent != Some(parent)
                || tag(id) != Some(kind)
                || crate::has_press_action(p, &cell)
                || node_bindings(p, &cell)
                    .any(|b| b.is_prop(PropId::ColSpan) || b.is_prop(PropId::RowSpan))
            {
                return Err((id, "use fixed th and td cells without spans"));
            }
        }
        let name = literal_text(p, &p.node(th), PropId::Id)
            .filter(|s| !s.trim().is_empty() && !s.contains(char::is_control) && !ids.contains(s))
            .ok_or((th, "give each th a distinct, nonempty literal id"))?;
        ids.push(name);
        if buttons(th, false)? > 1 {
            return Err((th, "give a sortable th a single button"));
        }
        actions += buttons(td, true)?;
    }
    if actions != 1 {
        return Err((row, "put one selection button in a body cell"));
    }
    Ok(WorkspaceTable {
        columns: ids.into_iter().map(alloc::string::String::from).collect(),
        button,
    })
}

/// Two specified values among width, height and ratio determine the image box.
#[inline]
pub fn uses_image_sizes(plan: &Plan) -> bool {
    use crate::Declaration::Set;
    use exact_core::style_ir::{image_needs_measurement, specifies_image_size};
    use exact_schema::StyleId::{AspectRatio, Height, Width};
    plan.nodes.iter().any(|node| {
        let specified = |key| {
            if key == Height {
                return crate::style_selection::definite_image_height(plan, node);
            }
            let bindings = node_bindings(plan, &node).filter(|b| b.is_style(key));
            bindings.last().is_some_and(|b| {
                // A numeric ratio can be zero.
                key == Width && !crate::may_return_unit(plan, &b, "")
                    || crate::lists::every_value(plan, &b, |v| {
                        let parsed = crate::parse_scalar_open(plan, &b, v);
                        matches!(parsed, Some(Set(v)) if specifies_image_size(v))
                    })
            })
        };
        node.node_type == NodeType::Image as u8
            && image_needs_measurement([Width, Height, AspectRatio].map(specified))
    })
}
