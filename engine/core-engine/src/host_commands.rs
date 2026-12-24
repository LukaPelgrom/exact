use super::*;
use exact_core_plan::host_facts::NATIVE_SHARE;
use HostCommand::*;

/// Ordered host command delivered after revision apply (`LLP 1258.001` D3).
/// A field name becomes a node only after the turn has projected its scene.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShareRequest<Id> {
    pub origin: Option<u32>,
    pub title: String,
    pub text: String,
    pub url: Option<String>,
    pub pictures: Vec<Id>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextReplacement {
    pub text: String,
    pub range: Option<[u32; 2]>,
    pub selection: ReplacementSelection,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum ReplacementSelection {
    Preserve = 0,
    Select = 1,
    Start = 2,
    End = 3,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostCommand<Id = u32, Target = u32> {
    SetScheme(u8),
    Focus(Id),
    SelectText(Id),
    ReplaceText(Id, Box<TextReplacement>),
    TextRange(Id, Box<TextRange>),
    RemoveAllRanges,
    Blur,
    /// The next modal in the same action must see the editor resigned.
    #[cfg(any(exact_modal_blur, not(exact_core_product)))]
    BlurBeforeModal(Id),
    #[cfg(exact_field_commands)]
    BlurField(Id),
    FocusWindow,
    HideWindow,
    SetWindowOpacity(u32),
    SetPageZoom(u64),
    ExitFullscreen,
    /// Top, right, bottom and left in layout units for the following aligned reveal.
    RevealInsets(Target, [i32; 4]),
    Reveal(Target, RevealPosition),
    /// A refused request still occupies its place in the ordered drain.
    Share(Option<Box<ShareRequest<Id>>>),
    /// Named scroll view and signed x/y distances as finite float bits.
    ScrollBy(Id, [u32; 2]),
    /// The authored URL. The host checks it, since only the host knows its schemes.
    OpenUrl(String),
    #[cfg(exact_mac_text_export)]
    TextExport(u32, Box<(String, String)>),
}

pub use exact_scene::selection_payload::RangeMode;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextRange {
    pub offsets: [u32; 2],
    pub mode: RangeMode,
    pub generation: u32,
    pub revision: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RevealPosition {
    Align { block: u8, inline: u8, smooth: bool },
    Offset(u32),
}

pub(super) enum RevealTarget {
    Element(String),
    Row(SlotId),
}

pub(super) type PendingHostCommand = HostCommand<String, RevealTarget>;

pub(super) struct CommandTarget {
    pub(super) node: u32,
    pub(super) slot: SlotId,
    unique: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum EditorCommand {
    Select,
    Range { offsets: [u32; 2], backward: bool },
    Replace(Box<TextReplacement>),
}

impl EditorCommand {
    pub fn read(name: &str, args: &[Value]) -> Option<(String, Self)> {
        use exact_core_plan::TextMethod;
        let method = exact_core_plan::text_method(name)?;
        let (id, args) = args.split_first()?;
        let id = id.as_str().filter(|s| !s.is_empty())?;
        let edit = match (method, args) {
            (TextMethod::Select, []) => Self::Select,
            (TextMethod::SelectionRange, [Value::Number(a), Value::Number(b), tail @ ..])
                if a.is_finite() && b.is_finite() && *a >= 0. && *b >= 0. =>
            {
                Self::Range {
                    offsets: [a.min(*b) as u32, *b as u32],
                    backward: range_mode(tail)? == RangeMode::Backward,
                }
            }
            (TextMethod::RangeText, args) => Self::Replace(replacement(args)?),
            _ => return None,
        };
        Some((id.to_owned(), edit))
    }
}

fn element_command(name: &str, args: &[Value]) -> Option<PendingHostCommand> {
    let (id, args) = args.split_first()?;
    let id = id.as_str().filter(|s| !s.is_empty())?.to_owned();
    match (name, args) {
        ("focus", _) => Some(Focus(id)),
        #[cfg(exact_field_commands)]
        ("blur", []) => Some(BlurField(id)),
        ("selectText", []) => Some(SelectText(id)),
        ("setSelectionRange", [Value::Number(a), Value::Number(b), tail @ ..])
            if a.is_finite() && b.is_finite() =>
        {
            Some(TextRange(
                id,
                Box::new(crate::TextRange {
                    offsets: [*a, *b].map(selection_offset),
                    mode: range_mode(tail)?,
                    generation: 0,
                    revision: 0,
                }),
            ))
        }
        ("setRangeText", args) => Some(ReplaceText(id, replacement(args)?)),
        ("scrollBy", [Value::Number(x), Value::Number(y)]) => {
            let delta = [*x as f32, *y as f32];
            delta
                .iter()
                .all(|v| v.is_finite())
                .then(|| ScrollBy(id, delta.map(f32::to_bits)))
        }
        _ => None,
    }
}

fn optional_word<'a>(args: &'a [Value], default: &'a str) -> Option<&'a str> {
    match args {
        [] => Some(default),
        [value] => value.as_str(),
        _ => None,
    }
}

fn range_mode(args: &[Value]) -> Option<RangeMode> {
    RangeMode::parse(optional_word(args, "none")?)
}

// Web IDL converts an unsigned long before HTML checks range order.
fn selection_offset(value: f64) -> u32 {
    if !cfg!(exact_host_appkit) {
        return value as u32;
    }
    value.trunc().rem_euclid(4_294_967_296.0) as u32
}

fn replacement(args: &[Value]) -> Option<Box<TextReplacement>> {
    let (text, rest) = args.split_first()?;
    let (range, mode) = match rest {
        [] => (None, "preserve"),
        [Value::Number(start), Value::Number(end), mode @ ..]
            if start.is_finite() && end.is_finite() && *start >= 0.0 && start <= end =>
        {
            let range = [*start, *end].map(selection_offset);
            if range[0] > range[1] {
                return None;
            }
            (Some(range), optional_word(mode, "preserve")?)
        }
        _ => return None,
    };
    let selection = match mode {
        "preserve" => ReplacementSelection::Preserve,
        "select" => ReplacementSelection::Select,
        "start" => ReplacementSelection::Start,
        "end" => ReplacementSelection::End,
        _ => return None,
    };
    Some(Box::new(TextReplacement {
        text: text.as_str()?.to_owned(),
        range,
        selection,
    }))
}

fn page_zoom(value: f64) -> u64 {
    // Preserve an invalid dynamic argument for the issuing window to refuse.
    if !value.is_finite() || value <= 0.0 {
        return f64::NAN.to_bits();
    }
    // An accumulated step around Actual Size must not create fractional overflow (LLP 1021).
    [0.5, 0.75, 0.85, 1., 1.15, 1.25, 1.5, 1.75, 2., 2.5, 3.]
        .into_iter()
        .find(|step| (value - step).abs() <= 1e-9)
        .unwrap_or_else(|| value.clamp(0.25, 5.0))
        .to_bits()
}

#[cfg(any(test, exact_mac_text_export))]
fn text_export(args: &[Value]) -> Option<Box<(String, String)>> {
    let [id, Value::Option(None), name, text] = args else {
        return None;
    };
    id.as_str()?;
    let (name, text) = (name.as_str()?, text.as_str()?);
    let (stem, ext) = name.rsplit_once('.')?;
    if name.len() > 255
        || stem.trim().is_empty()
        || name.starts_with('.')
        || name
            .chars()
            .any(|c| c.is_control() || r#"<>:"/\|?*"#.contains(c))
        || !["txt", "md", "tsv", "json"]
            .iter()
            .any(|suffix| ext.eq_ignore_ascii_case(suffix))
        || text.len() > 64 * 1024
        || text.contains('\0')
    {
        return None;
    }
    Some(Box::new((name.to_owned(), text.to_owned())))
}

fn share(args: &[Value], origin: Option<u32>) -> Option<Box<ShareRequest<String>>> {
    let [title, text, url, files] = args else {
        return None;
    };
    let pictures = match files {
        Value::Option(None) => Vec::new(),
        Value::List(entries) if !entries.is_empty() => entries
            .iter()
            .map(|entry| {
                // Only scene references are available without a file grant.
                entry
                    .as_str()?
                    .strip_prefix('#')
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
            })
            .collect::<Option<Vec<_>>>()?,
        _ => return None,
    };
    Some(Box::new(ShareRequest {
        origin,
        title: title.as_str().unwrap_or_default().to_owned(),
        text: text.as_str().unwrap_or_default().to_owned(),
        url: url.as_str().map(str::to_owned),
        pictures,
    }))
}

pub(super) fn alignment(block: &Value, inline: &Value) -> [u8; 2] {
    let align = |v: &Value, default| match v.as_str() {
        Some("start") => 0,
        Some("center") => 1,
        Some("end") => 2,
        Some("nearest") => 3,
        _ => default,
    };
    [align(block, 0), align(inline, 3)]
}

fn reveal<const DATA: bool, const SELECT: u32>(
    session: &mut exact_core_plan::Session<DATA, SELECT>,
    args: &[Value],
) -> Option<PendingHostCommand> {
    let options = |block: &Value, inline: &Value, behavior: &Value| {
        let [block, inline] = alignment(block, inline);
        RevealPosition::Align {
            block,
            inline,
            smooth: behavior.as_str() == Some("smooth"),
        }
    };
    let (target, position) = match args {
        [name, block, inline, behavior] => (
            RevealTarget::Element(name.as_str()?.to_owned()),
            options(block, inline, behavior),
        ),
        [name, key, block, inline, behavior, outer, offset] => {
            let outer = (!matches!(outer, Value::Option(None))).then_some(outer);
            let position = match offset {
                Value::Number(n) if n.is_finite() && (*n as f32).is_finite() => {
                    RevealPosition::Offset((*n as f32).to_bits())
                }
                Value::Option(None) => options(block, inline, behavior),
                _ => return None,
            };
            let block = block.as_str().unwrap_or("start");
            let row = session
                .reveal_row(name.as_str()?, key, block, outer)
                .ok()??;
            (RevealTarget::Row(row), position)
        }
        _ => return None,
    };
    Some(Reveal(target, position))
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    /// Deliver reveals and focus in action order with the frame. URLs still
    /// wait for acknowledgement and the account check.
    #[cfg(any(exact_list_reveals, exact_field_commands))]
    pub fn take_scene_commands(&mut self, shown: Acknowledgement, out: &mut Vec<HostCommand>) {
        if let Some((ack, commands)) = &mut self.window.in_flight_host_commands {
            if *ack == shown {
                out.extend(commands.extract_if(.., |c| match c {
                    Reveal(..) | RevealInsets(..) => cfg!(exact_list_reveals),
                    #[cfg(exact_field_commands)]
                    Focus(_) | Blur | BlurField(_) => true,
                    _ => false,
                }));
            }
        }
    }

    /// Drain host commands in order (LLP 1258.001 D3).
    pub(super) fn collect_host_commands(&mut self, origin: Option<exact_core::SlotId>) {
        if const { SELECT & exact_core_plan::HOST_COMMANDS == 0 } {
            return;
        }
        let authored = self.authored_test();
        // The authored viewport settles element and keyed list reveals itself.
        let reveal_targets = Self::HOST_REVEALS && !authored;
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let appkit = cfg!(exact_host_appkit);
        let apple = appkit || self.links.uikit_scene();
        let hostless_lists = reveal_targets && session.hostless_lists();
        let drained = session.drain_command_overloads(|name, n| match name {
            #[cfg(any(exact_modal_blur, not(exact_core_product)))]
            exact_core_plan::BLUR_BEFORE_MODAL => true,
            "setScheme" | "blur" => true,
            // The test viewport handles field focus but cannot present a window or a selection.
            "focus" => n != 0 || !authored,
            "share" => NATIVE_SHARE,
            #[cfg(exact_mac_text_export)]
            "saveFile" => n == 4,
            "selectText" | "setRangeText" => apple && !authored,
            "setSelectionRange" => !authored && (appkit || (apple && n == 3)),
            "scrollBy" => apple && Self::HOST_REVEALS && n == 3,
            "scrollIntoView" => reveal_targets && !(hostless_lists && n == 7),
            "openURL" => {
                n == 1
                    && (apple || exact_core_plan::ANDROID_URL_BRIDGE || cfg!(feature = "web-links"))
            }
            "removeAllRanges" => appkit,
            _ => appkit && exact_core_plan::appkit_command(name),
        });
        let session_id = self.view.scene.session();
        for (name, args) in drained {
            let command = match (name.as_str(), args.as_slice()) {
                #[cfg(exact_mac_text_export)]
                ("saveFile", args) => {
                    let activation = core::mem::take(&mut self.window.export_activation);
                    if activation == 0 || origin.is_none() {
                        continue;
                    }
                    let Some(request) = text_export(args) else {
                        continue;
                    };
                    TextExport(activation, request)
                }
                ("share", args) if NATIVE_SHARE => {
                    let numbers = &self.view.numbers;
                    let node = origin
                        .and_then(|id| numbers.held(id).or_else(|| session.reader().number(id)));
                    Share(share(args, node))
                }
                ("openURL", [url]) => {
                    let Some(url) = url.as_str() else { continue };
                    OpenUrl(url.to_owned())
                }
                ("setScheme", [arg, ..]) => {
                    let Some(raw) = arg.as_str() else { continue };
                    let scheme = match raw.trim().to_ascii_lowercase().as_str() {
                        "light" => 1u8,
                        "dark" => 2u8,
                        "system" | "auto" | "" => 0u8,
                        _ => continue,
                    };
                    if let Some(app) = self.window.app.as_ref() {
                        app.set_app_scheme(session_id, scheme);
                    } else {
                        self.window.local_app_scheme = scheme;
                    }
                    SetScheme(scheme)
                }
                ("focus", []) if appkit => FocusWindow,
                ("removeAllRanges", []) => RemoveAllRanges,
                #[cfg(any(exact_modal_blur, not(exact_core_product)))]
                (exact_core_plan::BLUR_BEFORE_MODAL, [id]) => {
                    BlurBeforeModal(id.as_str().expect("validated modal target").to_owned())
                }
                ("blur", args) if args.is_empty() || !cfg!(exact_field_commands) => Blur,
                ("hideWindow", []) => HideWindow,
                ("exitFullscreen", []) => ExitFullscreen,
                (exact_core_plan::PAGE_ZOOM_COMMAND, [Value::Number(value)]) => {
                    SetPageZoom(page_zoom(*value))
                }
                ("setWindowOpacity", [Value::Number(value)]) => {
                    // Refuse before rounding a value just outside the range back into it.
                    let opacity = if (0.0..=1.0).contains(value) {
                        *value as f32
                    } else {
                        f32::NAN
                    };
                    SetWindowOpacity(opacity.to_bits())
                }
                (name, args) => {
                    let command = if name == "scrollIntoView" {
                        // Revealing a row can move its window without a scene edit.
                        self.view.forget_frames();
                        reveal(session, args)
                    } else {
                        element_command(name, args)
                    };
                    let Some(command) = command else { continue };
                    command
                }
            };
            self.window.pending_host_commands.push(command);
        }
    }

    /// UIKit can apply the current snapshot at rest before taking another.
    /// AppKit instead needs the pending end to answer it at the clip's offset.
    pub(super) fn prepare_host_commands(&mut self) {
        self.collect_host_commands(None);
        #[cfg(all(exact_native, target_os = "ios"))]
        if const { exact_core_plan::PLACES && SELECT & exact_core_plan::WINDOWS != 0 } {
            if self.view.places_lists.is_none() {
                return;
            }
            let mut targets = None;
            for command in &self.window.pending_host_commands {
                if let Reveal(RevealTarget::Element(id), _) = command {
                    let by_id = targets.get_or_insert_with(|| self.command_targets());
                    if let (Some(session), Some(target)) = (self.session.as_mut(), by_id.get(id)) {
                        session.reveal_list_ancestors(target.slot);
                    }
                }
            }
        }
    }

    // Read only the target and its scroll ancestors, from the same scene as the command.
    fn reveal_insets(&mut self, target: exact_core::SlotId) {
        let Some(session) = self.session.as_ref() else {
            return;
        };
        let core = session.core();
        let reader = session.reader();
        let mut current = Some(target);
        while let Some(slot) = current {
            let Some(layout) = core.layout_output(slot) else {
                break;
            };
            current = layout.parent;
            let margin = slot == target;
            if !margin && !matches!(self.view.sites.site(core, slot), Some((Kind::Scroll, _))) {
                continue;
            }
            let edges = exact_core_plan::native_tables::scroll_edges(core, slot, margin);
            if edges != [0; 4] {
                if let Some(node) = self.view.numbers.held(slot).or_else(|| reader.number(slot)) {
                    self.window
                        .resolved_host_commands
                        .push(RevealInsets(node, edges));
                }
            }
        }
    }

    // Keep the first mounted match. Only picture sharing needs to know whether it is unique.
    pub(super) fn command_targets(&self) -> BTreeMap<String, CommandTarget> {
        let mut targets = BTreeMap::<_, CommandTarget>::new();
        let Some(session) = &self.session else {
            return targets;
        };
        let reader = session.reader();
        let numbers = &self.view.numbers;
        let target = |slot| {
            let row = reader.get(slot)?;
            let id = row.properties.owned(StringProperty::Id).ok()??;
            let node = numbers.held(slot).or_else(|| reader.number(slot))?;
            Some((id, node, slot))
        };
        for (id, node, slot) in self.mounted_slots(&reader).filter_map(target) {
            targets
                .entry(id)
                .and_modify(|entry| entry.unique = false)
                .or_insert(CommandTarget {
                    node,
                    slot,
                    unique: true,
                });
        }
        targets
    }

    /// Resolve pending host commands (`focus("id")` against post-projection `id -> node` map)
    /// in exact authored order (`LLP 1258.001` D3).
    pub(super) fn resolve_host_commands(&mut self) {
        if const { SELECT & exact_core_plan::HOST_COMMANDS == 0 } {
            return;
        }
        self.collect_host_commands(None);
        let pending = core::mem::take(&mut self.window.pending_host_commands);
        let targets = std::cell::OnceCell::new();
        for cmd in pending {
            let target = |id: &str| targets.get_or_init(|| self.command_targets()).get(id);
            let node = |id: &str| target(id).map(|t| t.node);
            let command = match cmd {
                Focus(id) => node(&id).map(Focus),
                #[cfg(exact_field_commands)]
                BlurField(id) => node(&id).map(BlurField),
                SelectText(id) => node(&id).map(SelectText),
                RemoveAllRanges => Some(RemoveAllRanges),
                TextRange(id, mut range) => node(&id).and_then(|n| {
                    let scene = self.view.scene.snapshot();
                    range.generation = scene.item(n)?.node.generation;
                    range.revision = scene.header.revision;
                    Some(TextRange(n, range))
                }),
                ReplaceText(id, edit) => node(&id).map(|n| ReplaceText(n, edit)),
                ScrollBy(id, delta) => node(&id).map(|n| ScrollBy(n, delta)),
                RevealInsets(..) => {
                    unreachable!("insets resolve after projection")
                }
                Reveal(destination, position) => {
                    let node = match destination {
                        RevealTarget::Element(id) => target(&id).map(|t| (t.node, t.slot)),
                        RevealTarget::Row(slot) => self.session.as_ref().and_then(|s| {
                            let reader = s.reader();
                            reader.get(slot)?;
                            let numbers = &self.view.numbers;
                            let node = numbers.held(slot).or_else(|| reader.number(slot))?;
                            Some((node, slot))
                        }),
                    };
                    let Some((node, slot)) = node else { continue };
                    if matches!(position, RevealPosition::Align { .. }) {
                        self.reveal_insets(slot);
                    }
                    Some(Reveal(node, position))
                }
                Share(request) => Some(Share(request.and_then(|r| {
                    let pictures = r
                        .pictures
                        .iter()
                        .map(|id| target(id).filter(|t| t.unique).map(|t| t.node))
                        .collect::<Option<Vec<_>>>()?;
                    Some(Box::new(ShareRequest {
                        origin: r.origin,
                        title: r.title,
                        text: r.text,
                        url: r.url,
                        pictures,
                    }))
                }))),
                OpenUrl(url) => Some(OpenUrl(url)),
                #[cfg(exact_mac_text_export)]
                TextExport(token, request) => Some(TextExport(token, request)),
                SetScheme(s) => Some(SetScheme(s)),
                Blur => Some(Blur),
                #[cfg(any(exact_modal_blur, not(exact_core_product)))]
                BlurBeforeModal(id) => Some(node(&id).map_or(Blur, BlurBeforeModal)),
                FocusWindow => Some(FocusWindow),
                HideWindow => Some(HideWindow),
                SetPageZoom(bits) => Some(SetPageZoom(bits)),
                SetWindowOpacity(bits) => Some(SetWindowOpacity(bits)),
                ExitFullscreen => Some(ExitFullscreen),
            };
            self.window.resolved_host_commands.extend(command);
        }
    }
}

#[cfg(test)]
mod tests;
