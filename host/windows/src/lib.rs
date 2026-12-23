//! Windows presentation trial (LLP 1197 D1 and D4). One engine per window.
use display::host::ExactApp;
pub use display::paint::{Effect, Quad};
pub use display::{Answer, Calls, Frame, Held};
#[cfg(feature = "player")]
pub use display::{AudioEvent, AudioTrack};
/// An off-thread interpreter for packaged TypeScript functions.
#[cfg(feature = "script")]
pub type Script = display::worker::Worker<false>;
use exact_core_plan::{app_source_names, vocab::NodeType, Links, StyleColumn};
#[cfg(all(windows, feature = "screen-capture"))]
pub use exact_pkg_screen_capture as screen_capture;
use exact_plan::Plan;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};
use std::{collections::HashMap, time::Duration};

#[cfg(all(windows, feature = "file-picker"))]
#[path = "win32/choose.rs"]
mod choose;
#[cfg(all(windows, feature = "clipboard-write"))]
pub mod clipboard;
#[cfg(feature = "fields")]
pub mod field;
#[cfg(feature = "picture-preview")]
mod picture;
#[cfg(feature = "picture-preview")]
pub use picture::PicturePreview;
#[cfg(feature = "player")]
mod playlist;
#[cfg(feature = "player")]
pub use playlist::PlaylistNames;
#[cfg(all(windows, feature = "titlebar"))]
pub mod titlebar;
#[cfg(windows)]
mod win32;
#[cfg(all(windows, feature = "new-document"))]
pub use choose::choose_file_or_new;
#[cfg(all(windows, feature = "file-picker"))]
pub use choose::{choose, choose_file, sort_file_names};

/// A new document has no path or permission to open the selected file.
#[cfg(feature = "new-document")]
pub enum DocumentChoice {
    Open(std::path::PathBuf),
    New,
    Cancel,
}

#[cfg(feature = "new-document")]
impl From<std::path::PathBuf> for DocumentChoice {
    fn from(path: std::path::PathBuf) -> Self {
        Self::Open(path)
    }
}

#[cfg(all(windows, feature = "system-theme"))]
pub use win32::app_dark_mode;
#[cfg(all(windows, feature = "quads"))]
pub use win32::run_animated;
#[cfg(all(windows, feature = "file-picker"))]
pub use win32::run_desktop;
#[cfg(all(windows, feature = "picker-result"))]
pub use win32::run_picker;
#[cfg(windows)]
pub use win32::{draw_frame, run, run_preview, run_program, run_with_calls, with_window};

#[cfg(all(windows, feature = "directwrite"))]
mod labels;
#[cfg(all(windows, feature = "directwrite", feature = "quads"))]
pub use labels::hardware::DeviceText;
#[cfg(all(windows, feature = "directwrite"))]
pub use labels::{Labels, Measurer as LabelMeasurer, Style as LabelStyle};
#[cfg(feature = "button-access")]
pub mod buttons;
#[cfg(feature = "loopback")]
mod loopback;
#[cfg(feature = "local-form")]
pub use loopback::LocalForm;
#[cfg(feature = "loopback")]
pub use loopback::LocalGet;
mod preview;
#[cfg(feature = "fields")]
pub use preview::Preview;
mod reads;
pub use reads::Host;
mod viewport;
#[cfg(feature = "web-pictures")]
mod web_pictures;
#[path = "win32/wheel.rs"]
mod wheel;
use display::paint::Effects;

type Sample<C> = dyn FnMut(&Host<C>, Duration, &mut HashMap<u32, Effect>) -> Result<Option<Duration>, String>
    + Send
    + std::panic::UnwindSafe;

/// A window samples its animation on the engine thread. The next deadline
/// and displayed commands change together after successful presentation.
pub struct Animation<C: Sources = ()> {
    sample: Option<Box<Sample<C>>>,
    next: Option<Duration>,
    projected: Option<u64>,
    effects: HashMap<u32, Effect>,
    pending: Vec<Quad>,
}

impl<C: Sources> Animation<C> {
    /// Each sample receives the live scene and elapsed window time. Use current
    /// node ids only. Return the next absolute sample time or None to sleep
    /// until the scene changes. Late samples skip directly to the current time.
    pub fn new(
        sample: impl FnMut(&Host<C>, Duration, &mut HashMap<u32, Effect>) -> Result<Option<Duration>, String>
            + Send
            + std::panic::UnwindSafe
            + 'static,
    ) -> Self {
        Self {
            sample: Some(Box::new(sample)),
            next: Some(Duration::ZERO),
            projected: None,
            effects: HashMap::new(),
            pending: Vec::new(),
        }
    }

    /// Use the engine clock and its committed offsets for passive keyed leaves.
    pub fn from_contract(host: &mut Host<C>) -> Option<Self> {
        host.project_positions()?;
        Some(Self {
            sample: None,
            next: Some(Duration::ZERO),
            projected: Some(0),
            effects: HashMap::new(),
            pending: Vec::new(),
        })
    }

    pub fn deadline(&self) -> Option<Duration> {
        self.next
    }

    pub fn dispatch(
        &mut self,
        host: &mut Host<C>,
        input: Input,
        now: Duration,
        spare: &mut Vec<u32>,
        batch: &mut Vec<Quad>,
        mut show: impl FnMut(Frame, Vec<Quad>) -> Result<(Frame, Vec<Quad>), String>,
    ) -> Result<bool, String> {
        dispatch_frame::<false, false, _>(
            host,
            input,
            spare,
            Some(batch),
            Some((self, now)),
            None,
            |frame, q, _, _| show(frame, q),
        )
    }
}

const LINKS: Links = Links {
    data: None,
    fetches: None,
    ..exact_core_link::dynamic(StyleColumn::Neutral)
};

#[cfg(any(
    feature = "range-text",
    feature = "text-export",
    feature = "before-unload"
))]
const fn display_tables() -> exact_core_plan::native_tables::NativeTables {
    let tables = exact_core_plan::native_tables::NativeTables::DYNAMIC;
    #[cfg(feature = "before-unload")]
    let tables = tables.with_before_unload();
    #[cfg(feature = "range-text")]
    let tables = tables.with_range_text();
    tables
}

#[cfg(feature = "player")]
use exact_core_plan::native_tables::NativeTables;

#[cfg(feature = "player")]
const fn media_tables<C: Sources>(tables: NativeTables) -> NativeTables {
    #[cfg(feature = "before-unload")]
    let tables = tables.with_before_unload();
    let tables = tables
        .with_media_time(C::MEDIA_TIME)
        .with_media_seek(C::MEDIA_SEEK)
        .with_media_rate(C::MEDIA_RATE)
        .with_media_volume(C::MEDIA_VOLUME);
    if C::TEXT_EXPORT {
        tables.with_text_export()
    } else {
        tables
    }
}

/// Read the selected regular file once, including a bound on concurrent growth.
#[cfg(any(feature = "script-file", feature = "player"))]
pub fn snapshot(path: &std::path::Path, limit: u64, too_large: &str) -> Result<Vec<u8>, String> {
    bounded_snapshot(path, limit)?.ok_or_else(|| too_large.to_owned())
}

/// Return None only when the regular file exceeds the snapshot budget.
#[cfg(any(feature = "script-file", feature = "player"))]
pub fn bounded_snapshot(path: &std::path::Path, limit: u64) -> Result<Option<Vec<u8>>, String> {
    use std::io::Read;
    let mut options = std::fs::File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0);
    }
    let file = options.open(path).map_err(|e| e.to_string())?;
    let metadata = file.metadata().map_err(|e| e.to_string())?;
    if !metadata.is_file() {
        return Err("Choose a regular file.".into());
    }
    if metadata.len() > limit {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    file.take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > limit {
        return Ok(None);
    }
    Ok(Some(bytes))
}

#[cfg(feature = "player")]
pub struct AudioFile {
    pub mime: &'static str,
    pub bytes: Box<[u8]>,
}

/// A window can play only these snapshots, addressed by opaque source IDs.
#[cfg(feature = "player")]
pub type AudioFiles = Arc<HashMap<String, AudioFile>>;

#[cfg(all(windows, feature = "player"))]
#[path = "win32/stream.rs"]
mod stream;
#[cfg(all(windows, feature = "player"))]
pub use stream::LocalTrack;

/// A window grants either immutable snapshots or selected local handles.
#[cfg(feature = "player")]
#[derive(Clone)]
pub enum MediaFiles {
    Snapshots(AudioFiles),
    #[cfg(windows)]
    Selected(Arc<HashMap<String, LocalTrack>>),
}

/// The packaged application supplies both the provider and its allowed sources.
pub trait Sources: Calls + Send + std::panic::UnwindSafe + 'static {
    /// Reserve PrintScreen or Control+Shift+PrintScreen for one presented command.
    #[cfg(feature = "global-shortcuts")]
    const GLOBAL_SHORTCUT: Option<&'static str> = None;
    /// Let F11 toggle the window frame and Escape restore it.
    #[cfg(feature = "full-screen")]
    const FULL_SCREEN: bool = false;
    /// Expose visible command buttons outside scrolling content.
    #[cfg(feature = "button-access")]
    const COMMAND_BUTTONS: bool = false;
    /// Extend the page into the title bar, where space beside its buttons moves
    /// the window. Needs COMMAND_BUTTONS and at most one text field, so the host
    /// knows where the named buttons are. Put no other control there, and leave
    /// room for the system buttons.
    #[cfg(feature = "titlebar")]
    const TITLE_BAR: bool = false;
    /// With COMMAND_BUTTONS, include visible buttons inside scroll areas.
    #[cfg(feature = "button-access")]
    const SCROLL_BUTTONS: bool = false;
    /// Include named, visible sliders in the command snapshot.
    #[cfg(all(feature = "button-access", feature = "slider"))]
    const RANGE_CONTROLS: bool = false;
    /// One permanent root owns plain arrows, including consecutive steps
    /// through the same data. No step may replace the navigation scope.
    #[cfg(feature = "paired-arrows")]
    const ROOT_ARROWS: bool = false;
    /// Let buttons bind the ROOT_ARROWS or ROOT_HORIZONTAL action for individual dispatch.
    #[cfg(feature = "paired-arrows")]
    const BUTTON_KEYS: bool = false;
    /// A permanent root handles plain Left and Right synchronously.
    /// Each step must preserve focus and the navigation scope.
    #[cfg(feature = "paired-arrows")]
    const ROOT_HORIZONTAL: bool = false;
    /// A permanent root moves one grid cursor synchronously. Name its
    /// focus target to group plain arrows or pair Home or End with one arrow.
    #[cfg(feature = "paired-arrows")]
    const ROOT_GRID: Option<&'static str> = None;
    /// Open a confirmed folder in a new window. Runs on a worker thread.
    #[cfg(feature = "folder-drop")]
    const OPEN_FOLDER: Option<fn(&std::path::Path) -> Result<(), String>> = None;
    /// One unshifted Ctrl+letter and the only picker result it may return.
    const PICKER_SHORTCUT: Option<&'static (char, &'static str)> = None;
    const NAMES: &'static [&'static str];
    /// Root state for consent and root derive for successful completion.
    #[cfg(feature = "post-attention")]
    const POST_ATTENTION: Option<(&'static str, &'static str)> = None;
    /// The packaged GET endpoint and its app.json, independent of the loaded plan.
    #[cfg(feature = "loopback")]
    fn local_get(&self) -> Option<&LocalGet> {
        None
    }
    #[cfg(feature = "loopback")]
    fn local_post(&self) -> Option<&str> {
        None
    }
    /// One explicitly requested snapshot at a time, shared with this window's worker.
    #[cfg(feature = "picture-preview")]
    fn preview(&self) -> Option<&PicturePreview> {
        None
    }
    /// The embedding presents one permanent native input or textarea.
    #[cfg(feature = "fields")]
    const SINGLE_INPUT: bool = false;
    /// Number of permanent native editors. Two requires paired-fields.
    #[cfg(feature = "fields")]
    const INPUTS: usize = Self::SINGLE_INPUT as usize;
    /// Offer F3 and Shift+F3 to the root from one permanent search input.
    #[cfg(feature = "fields")]
    const FIND_KEYS: bool = false;
    /// Bind Ctrl+Enter in one textarea to a button by their Contract ids.
    #[cfg(feature = "fields")]
    const CTRL_ENTER: Option<(&'static str, &'static str)> = None;
    /// Route Windows play, pause, toggle, previous and next commands to this audio window.
    #[cfg(feature = "player")]
    const MEDIA_KEYS: bool = false;
    /// A packaged playlist may present video from the same window-local map.
    #[cfg(feature = "player")]
    const VIDEO: bool = false;
    /// Deliver elapsed time and duration in seconds for the active media element.
    #[cfg(feature = "player")]
    const MEDIA_TIME: bool = false;
    /// Accept fastSeek(id, seconds) on a loaded, timed media element.
    #[cfg(feature = "player")]
    const MEDIA_SEEK: bool = false;
    /// Apply volume and muted to this window's current audio or video.
    #[cfg(feature = "player")]
    const MEDIA_VOLUME: bool = false;
    /// Apply playbackRate once the selected audio or video opens.
    #[cfg(feature = "player")]
    const MEDIA_RATE: bool = false;
    /// Publish play and pause for this window in the system media panel.
    /// Requires MEDIA_KEYS. Other apps can observe playback status.
    #[cfg(feature = "player")]
    const SYSTEM_PLAYBACK: bool = false;
    /// Also allow system track changes while minimized. The audio map
    /// must contain the queue and the view must handle both shortcuts.
    #[cfg(feature = "player")]
    const SYSTEM_TRACKS: bool = false;
    #[cfg(feature = "player")]
    fn audio(&self) -> Option<&AudioFiles> {
        None
    }
    /// Supply the media for the lifetime of this window.
    #[cfg(feature = "player")]
    fn media(&self) -> Option<MediaFiles> {
        self.audio().cloned().map(MediaFiles::Snapshots)
    }
    /// Permit a text export with the m3u8 extension only for these selected names.
    #[cfg(feature = "player")]
    fn playlist_names(&self) -> Option<&PlaylistNames> {
        None
    }
    /// Allow dragging plain text from a packaged link with a clipboard grant.
    #[cfg(feature = "text-drag")]
    const DRAG_TEXT: bool = false;
    /// The packaged application's app.json, supplied by the embedding.
    #[cfg(any(feature = "copy-text", feature = "global-shortcuts"))]
    const MANIFEST: Option<&'static str> = None;
    #[cfg(any(feature = "copy-text", feature = "global-shortcuts"))]
    fn output_manifest(&self) -> Option<&str> {
        Self::MANIFEST
    }
    /// Allow an application with a chosen-document write grant to export text.
    #[cfg(feature = "text-export")]
    const TEXT_EXPORT: bool = false;
}

impl Sources for () {
    const NAMES: &'static [&'static str] = &[];
}

#[cfg(any(feature = "loopback", feature = "global-shortcuts"))]
fn require_grant(manifest: &serde_json::Value, grant: &str) -> Result<(), String> {
    let grants = manifest["grants"].as_array();
    if !grants.is_some_and(|grants| grants.iter().any(|g| g == grant)) {
        return Err(format!("add {grant} to app.json"));
    }
    Ok(())
}

/// Only checked plans can reach CreateWindowExW. The loose-plan runner has
/// no application functions, network, picture loader or native editor.
pub struct Program {
    app: Arc<ExactApp>,
    #[cfg(all(windows, feature = "before-unload"))]
    guarded: bool,
    #[cfg(feature = "local-stream")]
    stream: Option<display::PostStream>,
    #[cfg(windows)]
    caption: bool,
    links: Links,
    next: AtomicU64,
    url: String,
    #[cfg(all(windows, feature = "directwrite"))]
    directwrite: bool,
}

impl Program {
    pub fn decode(bytes: &[u8], url: &str) -> Result<Self, String> {
        Self::admit(preview::decode(bytes)?, url)
    }

    /// Compare native paragraph layout with the default bitmap preview.
    #[cfg(all(windows, feature = "directwrite"))]
    pub fn with_directwrite(mut self) -> Self {
        self.directwrite = true;
        self
    }

    pub fn app(&self) -> &ExactApp {
        &self.app
    }

    pub fn admit(plan: Plan, url: &str) -> Result<Self, String> {
        Self::checked(plan, url, &())
    }

    fn checked<C: Sources>(plan: Plan, url: &str, _calls: &C) -> Result<Self, String> {
        #[cfg(feature = "paired-arrows")]
        wheel::check_arrows::<C>(&plan)?;
        let pictures = reads::pictures(&plan, _calls);
        let offline = reads::offline(&plan, _calls);
        #[cfg(feature = "post-attention")]
        if C::POST_ATTENTION.is_some() && (offline || _calls.local_post().is_none()) {
            return Err("post attention requires a packaged POST".into());
        }
        if !offline {
            match reads::local(_calls) {
                #[cfg(feature = "loopback")]
                Some(local) => local.admit(&plan, _calls.local_post())?,
                _ => reads::admit(&plan)?,
            }
        }
        let links = if C::NAMES.is_empty() && offline {
            LINKS
        } else if pictures {
            exact_core_link::dynamic_images(StyleColumn::Neutral)
        } else {
            exact_core_link::dynamic(StyleColumn::Neutral)
        };
        #[cfg(any(feature = "copy-text", feature = "global-shortcuts"))]
        let output_manifest = _calls.output_manifest();
        #[cfg(feature = "global-shortcuts")]
        buttons::check_shortcut::<C>(&plan, output_manifest)?;
        #[cfg(feature = "copy-text")]
        let writer = match output_manifest {
            Some(json) if exact_core_plan::clipboard_writer_required(&plan) => {
                let manifest = serde_json::from_str(json).map_err(|e| format!("app.json: {e}"))?;
                exact_core_link::clipboard_writer(&plan, &manifest)?
            }
            _ => false,
        };
        #[cfg(not(feature = "copy-text"))]
        let writer = false;
        let links = links.with_clipboard_writer(writer);
        #[cfg(feature = "before-unload")]
        let guarded = {
            let event = exact_plan::EventKind::Beforeunload;
            let mut listeners = exact_core_plan::native_tables::listeners(&plan, event);
            if let Some((_, node)) = listeners.next() {
                if node.parent.is_some()
                    || node.arm.is_some()
                    || node.node_type != NodeType::View as u8
                    || listeners.next().is_some()
                    || plan.handlers.iter().filter(|h| h.event == event).count() != 1
                {
                    return Err(
                        "Windows needs one beforeunload listener on a permanent root view".into(),
                    );
                }
                true
            } else {
                false
            }
        };
        #[cfg(all(not(feature = "before-unload"), feature = "range-text"))]
        let guarded = false;
        #[cfg(feature = "range-text")]
        let range =
            C::INPUTS != 0 && exact_core_plan::any_command(&plan, |name, _| name == "setRangeText");
        #[cfg(all(not(feature = "range-text"), feature = "before-unload"))]
        let range = false;
        #[cfg(any(feature = "range-text", feature = "before-unload"))]
        let links = if guarded || range {
            Links {
                native: Some(&const { display_tables() }),
                ..links
            }
        } else {
            links
        };
        #[cfg(feature = "player")]
        let mut audio = _calls.media().is_some();
        #[cfg(feature = "player")]
        let mut video = C::VIDEO && audio && !pictures;
        #[cfg(feature = "text-export")]
        let links = if C::TEXT_EXPORT
            && exact_core_plan::any_command(&plan, |name, n| name == "saveFile" && n == 4)
        {
            let manifest: serde_json::Value = serde_json::from_str(output_manifest.unwrap_or("{}"))
                .map_err(|e| format!("app.json: {e}"))?;
            if !manifest["grants"]
                .as_array()
                .is_some_and(|grants| grants.iter().any(|g| g == "fs.write doc:/"))
            {
                return Err(
                    "saveFile with text requires the fs.write doc:/ grant in app.json".into(),
                );
            }
            Links {
                native: Some(&const { display_tables().with_text_export() }),
                ..links
            }
        } else {
            links
        };
        #[cfg(feature = "player")]
        let links = if audio {
            Links {
                native: Some(if video {
                    &const { media_tables::<C>(NativeTables::DESKTOP_VIDEO) }
                } else {
                    &const { media_tables::<C>(NativeTables::DESKTOP_AUDIO) }
                }),
                ..links
            }
        } else {
            links
        };
        let admission = if C::NAMES.is_empty() && offline {
            links.admit_selected::<false>(&plan)?
        } else {
            links.admit_selected::<true>(&plan)?
        };
        #[cfg(feature = "fields")]
        if C::INPUTS != 0 {
            field::admit::inputs(&plan, C::INPUTS, C::FIND_KEYS)?;
        }
        let mut caption = false;
        for node in plan.nodes.iter() {
            use NodeType::*;
            match NodeType::from_wire(node.node_type) {
                #[cfg(feature = "follow-end")]
                Some(ScrollView) => {
                    exact_core_plan::lists::plain_follow_end(&plan, &node)?;
                }
                #[cfg(not(feature = "follow-end"))]
                Some(ScrollView) => (),
                #[cfg(not(feature = "slider"))]
                Some(Control) if exact_core_plan::range_input(&plan, &node) => {
                    return Err("Enable the slider feature for input type=range on Windows".into());
                }
                Some(View | Text | List | Pressable | Control) => (),
                Some(Image) if pictures => (),
                Some(Image) => return Err(reads::no_pictures(&plan)),
                Some(Head) => {
                    if caption
                        || node.arm.is_some()
                        || !node.parent.is_some_and(|id| {
                            let parent = plan.node(id);
                            parent.parent.is_none()
                                && parent.arm.is_none()
                                && parent.node_type == View as u8
                        })
                        || node.bindings.len != 1
                        || !node.bindings.iter().all(|id| {
                            let b = plan.binding(id);
                            b.kind == exact_plan::BindingKind::Prop
                                && b.id == exact_core_plan::vocab::PropId::HeadTitle as u16
                        })
                    {
                        return Err(
                            "put one permanent head with only a title under the root view".into(),
                        );
                    }
                    caption = true;
                }
                #[cfg(feature = "player")]
                Some(Video) if audio && exact_core_plan::native_tables::is_audio(&plan, &node) => {
                    audio = false;
                }
                #[cfg(feature = "player")]
                Some(Video) if video && !exact_core_plan::native_tables::is_audio(&plan, &node) => {
                    video = false;
                }
                #[cfg(feature = "fields")]
                Some(TextInput) if C::INPUTS != 0 => (),
                Some(TextInput) => return Err(
                    "This display has no text field. Build exact-windows with --features fields."
                        .into(),
                ),
                Some(kind) => return Err(format!("Windows preview cannot display {kind:?}")),
                None => return Err("unknown node type".into()),
            }
        }
        if let Some(name) = app_source_names(&plan).find(|name| !C::NAMES.contains(name)) {
            return Err(format!("Missing Windows application function `{name}`"));
        }
        if exact_core_plan::native_tables::plan_uses_transfers(&plan) {
            #[cfg(feature = "text-drag")]
            viewport::admit_drag::<C>(&plan, writer)?;
            #[cfg(not(feature = "text-drag"))]
            return Err("Windows preview does not support Contract drag and drop".into());
        }
        if !plan.modules.is_empty() {
            return Err("Windows preview cannot load native modules".into());
        }
        let mut command = None;
        exact_core_plan::any_command(&plan, |name, arity| match (name, arity) {
            ("focus", 1) | ("preventDefault", 0) | ("scrollIntoView", 4) => false,
            #[cfg(feature = "before-unload")]
            ("close", 0) => false,
            ("scrollIntoView", 7) if cfg!(feature = "list-seek") => false,
            #[cfg(feature = "range-text")]
            ("setRangeText", 2 | 4 | 5) if C::INPUTS != 0 => false,
            ("copyText", 1) if writer => false,
            #[cfg(feature = "player")]
            ("fastSeek", 2) if C::MEDIA_SEEK && C::MEDIA_TIME => false,
            #[cfg(feature = "text-export")]
            ("saveFile", 4) if C::TEXT_EXPORT => false,
            _ => {
                command = Some(name.to_owned());
                true
            }
        });
        if let Some(command) = command {
            return Err(format!(
                "Windows preview cannot execute the host command {command}"
            ));
        }
        if plan.bindings.iter().any(|binding| {
            binding.kind == exact_plan::BindingKind::Prop
                && binding.id == exact_core_plan::vocab::PropId::Target as u16
        }) {
            return Err("Windows preview does not support link targets".into());
        }
        exact_core_plan::require_supported::<{ u32::MAX }>(&admission)?;
        let app = ExactApp::new(plan);
        #[cfg(feature = "local-stream")]
        let stream = match _calls.local_get() {
            Some(local) => display::PostStream::from_manifest(app.plan(), &local.manifest)?,
            None => None,
        };
        Ok(Self {
            app,
            #[cfg(all(windows, feature = "before-unload"))]
            guarded,
            #[cfg(feature = "local-stream")]
            stream,
            #[cfg(windows)]
            caption,
            links,
            next: AtomicU64::new(1),
            url: url.into(),
            #[cfg(all(windows, feature = "directwrite"))]
            directwrite: false,
        })
    }
}

/// Client coordinates are physical pixels. Wheel travel is in layout pixels.
#[derive(Clone, Copy)]
pub enum Input {
    Size(u32, u32),
    /// A physical extent and DPI for a window with a persistent viewport.
    Resize((u32, u32), u32),
    Down(i32, i32),
    #[cfg(feature = "slider")]
    Drag(i32),
    Up(i32, i32),
    /// Primary release with the modifiers from the window message.
    MouseUp(i32, i32, Held),
    /// Secondary press at a client point, or on the focused control.
    Context(Option<(i32, i32)>),
    Cancel,
    Wheel(i32, i32, f32),
    Stroke(&'static str, Held, bool),
    #[cfg(feature = "fields")]
    FieldFocus(bool),
    #[cfg(feature = "fields")]
    FieldTab(bool),
    Expose,
    Tick,
    Close,
}

/// A window gives messages the identity of the targets visible at receipt.
#[derive(Clone, Default)]
pub struct Targets {
    #[cfg(feature = "button-access")]
    buttons: buttons::Slot,
    #[cfg(feature = "picker-result")]
    picker: Option<&'static (char, &'static str)>,
    #[cfg(all(windows, feature = "post-attention"))]
    attention: Option<Arc<std::sync::Mutex<win32::attention::Attention>>>,
    #[cfg(all(windows, feature = "player"))]
    playback: Option<Arc<std::sync::Mutex<win32::playback::Status>>>,
    #[cfg(all(windows, feature = "system-theme"))]
    dark: Arc<std::sync::atomic::AtomicBool>,
    #[cfg(windows)]
    caption: Option<Arc<std::sync::Mutex<Option<Vec<u16>>>>>,
    #[cfg(all(windows, feature = "fields"))]
    field: Arc<std::sync::Mutex<win32::entry::Pending>>,
    version: Arc<AtomicU64>,
    #[cfg(all(windows, feature = "copy-text"))]
    copies: Arc<std::sync::Mutex<win32::copies::Pending>>,
    #[cfg(all(windows, feature = "shortcut-menu"))]
    popup: Arc<std::sync::Mutex<win32::shortcut::Pending>>,
}

pub struct Message {
    #[cfg(all(windows, feature = "text-drag"))]
    lift: Option<Arc<win32::lift::Ticket>>,
    #[cfg(feature = "button-access")]
    button: Option<buttons::Request>,
    input: Input,
    #[cfg(all(windows, feature = "slider"))]
    drag: Option<win32::Drag>,
    #[cfg(all(windows, feature = "post-attention"))]
    minimized_at: u64,
    #[cfg(all(windows, feature = "player"))]
    navigation: Option<std::sync::Weak<()>>,
    #[cfg(feature = "fields")]
    field: Option<field::Event>,
    #[cfg(all(windows, feature = "copy-text"))]
    press: Option<u64>,
    #[cfg(all(windows, feature = "text-export"))]
    save: Option<Box<win32::save::Job>>,
    #[cfg(all(windows, feature = "shortcut-menu"))]
    choice: Option<(Arc<display::host::shortcut::Shortcut>, usize)>,
    window: Targets,
    version: u64,
}

#[cfg(feature = "picker-result")]
mod picker;

struct Viewport {
    #[cfg(feature = "fields")]
    entries: [Option<field::Entry>; field::LIMIT],
    targets: Targets,
    text: TextLayer,
    wheel_since: u64,
    sampled: bool,
    pending: Vec<Quad>,
    revision: u64,
    pixels: (u32, u32),
    shown: (u32, u32),
    #[cfg(all(windows, feature = "directwrite"))]
    labels: Option<labels::Labels>,
}

#[derive(Default, Clone)]
pub struct TextLayer {
    #[cfg(all(windows, feature = "directwrite"))]
    labels: Option<Arc<[labels::Ink]>>,
}

impl TextLayer {
    pub fn len(&self) -> usize {
        #[cfg(all(windows, feature = "directwrite"))]
        if let Some(labels) = &self.labels {
            return labels.len();
        }
        0
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

pub struct Display<C: Sources = ()> {
    pub host: Host<C>,
    view: Viewport,
    spare: Vec<u32>,
    batch: Vec<Quad>,
}

fn layout((w, h): (u32, u32), dpi: u32) -> Result<(u32, u32), String> {
    if dpi == 0 || w == 0 || h == 0 {
        return Err("cannot lay out a window without a client area and DPI".into());
    }
    let logical = |n: u32| ((n as u64 * 96 + dpi as u64 / 2) / dpi as u64).max(1) as u32;
    Ok((logical(w), logical(h)))
}

impl Display {
    pub fn boot(plan: Plan, pixels: (u32, u32), dpi: u32) -> Result<Self, String> {
        Self::open(&Program::admit(plan, "/")?, pixels, dpi, || {})
    }

    pub fn open(
        program: &Program,
        pixels: (u32, u32),
        dpi: u32,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, String> {
        Self::start(program, (), pixels, dpi, Targets::default(), wake)
    }
}

impl<C: Sources> Display<C> {
    /// Bind a trusted plan to one window's provider. Loose plans never use this path.
    pub fn with_calls(
        plan: Plan,
        calls: C,
        pixels: (u32, u32),
        dpi: u32,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let program = Program::checked(plan, "/", &calls)?;
        let targets = Targets {
            #[cfg(feature = "picker-result")]
            picker: C::PICKER_SHORTCUT,
            ..Default::default()
        };
        Self::start(&program, calls, pixels, dpi, targets, wake)
    }

    fn start(
        program: &Program,
        calls: C,
        pixels: (u32, u32),
        dpi: u32,
        targets: Targets,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let size = layout(pixels, dpi)?;
        let id = program.next.fetch_add(1, Ordering::Relaxed);
        #[cfg(all(windows, feature = "directwrite"))]
        let labels = program
            .directwrite
            .then(labels::Labels::new)
            .transpose()
            .map_err(|e| e.to_string())?;
        #[cfg(all(windows, feature = "directwrite"))]
        let platform = match &labels {
            Some(labels) => labels.platform(),
            None => display::font::platform(program.app.plan())?,
        };
        #[cfg(not(all(windows, feature = "directwrite")))]
        let platform = display::font::platform(program.app.plan())?;
        let host = if C::NAMES.is_empty() && reads::offline(program.app.plan(), &calls) {
            Host::boot_window_measured(
                &program.app,
                (id, &program.url),
                (calls, Default::default()),
                size,
                program.links,
                wake,
                platform,
            )?
        } else {
            let wake = Arc::new(wake);
            let notify = Arc::downgrade(&wake);
            #[cfg(feature = "picture-preview")]
            let pictures = reads::provider(program.app.plan(), &calls, notify.clone())?;
            #[cfg(feature = "loopback")]
            let local = calls.local_get().is_some();
            let http = reads::open(program.app.plan(), &calls)?;
            let mut host = Host::boot_window_measured(
                &program.app,
                (id, &program.url),
                (calls, http),
                size,
                program.links,
                move || wake(),
                platform,
            )?;
            #[cfg(feature = "picture-preview")]
            if let Some(install) = pictures {
                install(&mut host);
            }
            #[cfg(feature = "loopback")]
            if local {
                host.loopback_with(program.app.plan())?;
                #[cfg(feature = "post-attention")]
                if let Some((gate, success)) = C::POST_ATTENTION {
                    host.post_attention(gate, success)?;
                }
                #[cfg(feature = "local-stream")]
                if let Some(stream) = &program.stream {
                    host.stream_with(stream.clone(), |_thread| {
                        // Socket shutdown can leave a synchronous receive waiting for the peer.
                        #[cfg(windows)]
                        {
                            use std::os::windows::io::AsRawHandle;
                            // SAFETY: the dedicated reader owns this thread until its handle drops.
                            unsafe {
                                windows_sys::Win32::System::IO::CancelSynchronousIo(
                                    _thread.as_raw_handle(),
                                );
                            }
                        }
                    })?;
                }
            }
            host.wake_with(Box::new(move || {
                if let Some(wake) = notify.upgrade() {
                    wake();
                }
            }));
            // An answer can arrive between boot and installing the mailbox wake.
            host.settle()?;
            host
        };
        #[cfg(any(feature = "fields", feature = "follow-end"))]
        let mut host = host;
        #[cfg(feature = "follow-end")]
        host.scroll_scale(dpi as f32 / 96.);
        Ok(Self {
            view: Viewport {
                #[cfg(feature = "fields")]
                entries: field::mount(&mut host)?,
                targets,
                text: TextLayer::default(),
                wheel_since: 1,
                sampled: false,
                pending: Vec::new(),
                revision: 0,
                pixels,
                shown: pixels,
                #[cfg(all(windows, feature = "directwrite"))]
                labels,
            },
            host,
            spare: Vec::new(),
            batch: Vec::new(),
        })
    }

    pub fn targets(&self) -> Targets {
        self.view.targets.clone()
    }

    fn receive(&mut self, message: Message) -> Result<Option<Input>, String> {
        let input = self.view.accept(&message);
        #[cfg(feature = "button-access")]
        if let (Some(_), Some(request)) = (input, message.button) {
            request.deliver(&mut self.host)?;
        }
        #[cfg(feature = "fields")]
        if let (Some(_), Some(event)) = (input, message.field) {
            self.deliver_field(event, message.version)?;
        }
        Ok(input)
    }

    pub fn deliver(
        &mut self,
        message: Message,
        show: impl FnMut(Frame, (u32, u32)) -> Result<Frame, String>,
    ) -> Result<bool, String> {
        let Some(input) = self.receive(message)? else {
            return Ok(true);
        };
        self.dispatch(input, show)
    }

    pub fn dispatch(
        &mut self,
        input: Input,
        mut show: impl FnMut(Frame, (u32, u32)) -> Result<Frame, String>,
    ) -> Result<bool, String> {
        dispatch_frame::<false, false, _>(
            &mut self.host,
            input,
            &mut self.spare,
            None,
            None,
            Some(&mut self.view),
            |frame, batch, pixels, _| show(frame, pixels).map(|frame| (frame, batch)),
        )
    }

    #[cfg(windows)]
    pub fn composed_text(
        &mut self,
        message: Message,
        animation: Option<(&mut Animation<C>, Duration)>,
        show: impl FnMut(Frame, Vec<Quad>, (u32, u32), TextLayer) -> Result<(Frame, Vec<Quad>), String>,
    ) -> Result<bool, String> {
        let Some(input) = self.receive(message)? else {
            return Ok(true);
        };
        dispatch_frame::<true, true, _>(
            &mut self.host,
            input,
            &mut self.spare,
            Some(&mut self.batch),
            animation,
            Some(&mut self.view),
            show,
        )
    }

    /// Retain the hardware commands and the hit map for the same displayed frame.
    pub fn composed(
        &mut self,
        message: Message,
        animation: Option<(&mut Animation<C>, Duration)>,
        mut show: impl FnMut(Frame, Vec<Quad>, (u32, u32)) -> Result<(Frame, Vec<Quad>), String>,
    ) -> Result<bool, String> {
        let Some(input) = self.receive(message)? else {
            return Ok(true);
        };
        dispatch_frame::<true, false, _>(
            &mut self.host,
            input,
            &mut self.spare,
            Some(&mut self.batch),
            animation,
            Some(&mut self.view),
            |frame, batch, pixels, _| show(frame, batch, pixels),
        )
    }
}

pub fn dispatch(
    host: &mut Host,
    input: Input,
    show: impl FnMut(Frame) -> Result<Frame, String>,
) -> Result<bool, String> {
    dispatch_reusing(host, input, &mut Vec::new(), show)
}

/// Reuse at most one retired allocation per engine, up to eight MiB.
pub fn dispatch_reusing(
    host: &mut Host,
    input: Input,
    spare: &mut Vec<u32>,
    mut show: impl FnMut(Frame) -> Result<Frame, String>,
) -> Result<bool, String> {
    dispatch_layers(host, input, spare, None, |frame, quads| {
        show(frame).map(|frame| (frame, quads))
    })
}

/// Retain the commands belonging to the displayed frame across expose events.
pub fn dispatch_layers(
    host: &mut Host,
    input: Input,
    spare: &mut Vec<u32>,
    batch: Option<&mut Vec<Quad>>,
    mut show: impl FnMut(Frame, Vec<Quad>) -> Result<(Frame, Vec<Quad>), String>,
) -> Result<bool, String> {
    dispatch_frame::<false, false, _>(host, input, spare, batch, None, None, |frame, q, _, _| {
        show(frame, q)
    })
}

/// A hardware presenter clears its target before drawing a nonempty batch.
/// Only frames with no commands carry a pixel buffer.
pub fn dispatch_composed(
    host: &mut Host,
    input: Input,
    spare: &mut Vec<u32>,
    batch: &mut Vec<Quad>,
    animation: Option<(&mut Animation, Duration)>,
    mut show: impl FnMut(Frame, Vec<Quad>) -> Result<(Frame, Vec<Quad>), String>,
) -> Result<bool, String> {
    dispatch_frame::<true, false, _>(
        host,
        input,
        spare,
        Some(batch),
        animation,
        None,
        |frame, q, _, _| show(frame, q),
    )
}

fn position<C: Sources>(host: &Host<C>, view: Option<&Viewport>, x: i32, y: i32) -> (f32, f32) {
    let Some(view) = view else {
        return (x as f32, y as f32);
    };
    #[cfg(all(windows, feature = "directwrite"))]
    if let Some(labels) = &view.labels {
        return labels.shown.logical(x, y);
    }
    // Invert the displayed stretch, including rounding at fractional DPI.
    let (width, height) = host
        .presented()
        .map_or(host.size(), |p| (p.frame.width, p.frame.height));
    (
        x as f32 * width as f32 / view.shown.0 as f32,
        y as f32 * height as f32 / view.shown.1 as f32,
    )
}

fn dispatch_frame<const HARDWARE: bool, const COLLECT: bool, C: Sources>(
    host: &mut Host<C>,
    input: Input,
    spare: &mut Vec<u32>,
    mut batch: Option<&mut Vec<Quad>>,
    mut animation: Option<(&mut Animation<C>, Duration)>,
    mut view: Option<&mut Viewport>,
    mut show: impl FnMut(Frame, Vec<Quad>, (u32, u32), TextLayer) -> Result<(Frame, Vec<Quad>), String>,
) -> Result<bool, String> {
    if (!C::NAMES.is_empty() || cfg!(any(feature = "loopback", feature = "reads")))
        && !matches!(input, Input::Close)
    {
        host.settle()?;
    }
    let revision = animation
        .as_ref()
        .and_then(|(a, _)| a.projected)
        .and_then(|_| host.presentation_offsets().map(|p| p.0));
    if let Some((a, _)) = animation.as_mut() {
        if a.projected != revision {
            a.next = Some(Duration::ZERO);
        }
    }
    let expose = matches!(input, Input::Expose);
    #[cfg(feature = "slider")]
    if matches!(input, Input::Size(..) | Input::Resize(..)) {
        host.pointer_leave();
    }
    match input {
        Input::Size(w, h) | Input::Resize((w, h), _) if w == 0 || h == 0 => (),
        Input::Size(w, h) | Input::Resize((w, h), _) => {
            let pixels = (w, h);
            let size = if let Input::Resize(_, dpi) = input {
                layout(pixels, dpi)?
            } else {
                pixels
            };
            if view.is_none() && size != pixels {
                return Err("scaled input needs a window viewport".into());
            }
            #[cfg(feature = "follow-end")]
            host.scroll_scale(pixels.1 as f32 / size.1 as f32);
            if size != host.size() {
                host.resize(size)?;
            }
            if let Some(v) = view.as_mut() {
                v.pixels = pixels;
            }
        }
        Input::Down(px, py) => {
            let (x, y) = position(host, view.as_deref(), px, py);
            host.pointer_down(x, y)?;
        }
        #[cfg(feature = "slider")]
        Input::Drag(px) => host.drag_slider(position(host, view.as_deref(), px, 0).0),
        Input::Up(px, py) => {
            let (x, y) = position(host, view.as_deref(), px, py);
            host.pointer_up(x, y)?;
        }
        Input::MouseUp(px, py, held) => {
            let (x, y) = position(host, view.as_deref(), px, py);
            host.pointer_up_with(x, y, held)?;
        }
        Input::Context(at) => {
            let at = at.map(|(x, y)| position(host, view.as_deref(), x, y));
            host.context_menu(at)?;
        }
        Input::Cancel => host.pointer_leave(),
        Input::Wheel(px, py, dy) => {
            let (x, y) = position(host, view.as_deref(), px, py);
            host.wheel(x, y, dy)?;
        }
        #[cfg(feature = "fields")]
        input @ (Input::FieldFocus(_) | Input::FieldTab(_)) => {
            if let Some(field) = view.as_ref().and_then(|v| v.entries[0].as_ref()) {
                field.route(host, input)?;
            }
        }
        // A focused field receives text from its native store, including
        // space and backspace. Let Tab move through the shared focus order.
        #[cfg(feature = "fields")]
        Input::Stroke(key, _, _)
            if key != "Tab"
                && C::INPUTS != 0
                && view.as_ref().is_some_and(|v| {
                    v.entries.iter().flatten().any(|entry| entry.focused(host))
                }) =>
        {
            ()
        }
        Input::Stroke(key, held, repeat) => {
            if host.stroke(key, held, repeat)? != display::After::Stay {
                return Ok(false);
            }
        }
        #[cfg(feature = "before-unload")]
        Input::Close if !host.request_close()? => (),
        Input::Close => return Ok(false),
        Input::Expose | Input::Tick => (),
    }
    #[cfg(feature = "before-unload")]
    if host.take_close() {
        return Ok(false);
    }
    let mut due = animation
        .as_ref()
        .is_some_and(|(a, now)| a.next.is_some_and(|t| t <= *now));
    let dest = view.as_ref().map_or(host.size(), |v| v.pixels);
    let resized = view.as_ref().is_some_and(|v| v.shown != dest);
    #[cfg(all(windows, feature = "directwrite"))]
    let native = view.as_ref().is_some_and(|v| v.labels.is_some());
    #[cfg(not(all(windows, feature = "directwrite")))]
    let native = false;
    due |= native && resized;
    due |= !COLLECT && view.as_ref().is_some_and(|v| !v.text.is_empty());
    if (expose || resized) && !host.stale() && !due {
        if let Some(previous) = host.presented() {
            show(
                previous.frame.clone(),
                batch.as_deref().cloned().unwrap_or_default(),
                dest,
                view.as_ref().map(|v| v.text.clone()).unwrap_or_default(),
            )?;
            if let Some(v) = view.as_mut() {
                v.publish(false, false);
                #[cfg(feature = "button-access")]
                v.publish_buttons(host, &previous.controls);
            }
        }
    }
    // Acknowledging a frame can release a queued revision. Show that one
    // before sleeping for the next input, too.
    while host.stale() || due {
        due = false;
        const LIMIT: usize = 2 * 1024 * 1024;
        let (width, height) = if native { dest } else { host.size() };
        let count = width as usize * height as usize;
        let limit = LIMIT.min(count.saturating_mul(2));
        let mut pixels = std::mem::take(spare);
        if pixels.capacity() > limit {
            pixels = Vec::new();
        } else if pixels.capacity() != 0 && pixels.capacity() < count && count <= LIMIT {
            pixels = Vec::with_capacity(count.next_power_of_two());
        }
        // Keep the displayed commands available until the presenter accepts
        // their replacement, even when a resize switches to a CPU upload.
        let mut commands = if let Some((a, _)) = animation.as_mut() {
            std::mem::take(&mut a.pending)
        } else if let Some(v) = view.as_mut() {
            std::mem::take(&mut v.pending)
        } else {
            Vec::new()
        };
        let mut next = None;
        let effects = if let Some((a, now)) = animation.as_mut() {
            a.effects.clear();
            let effects = if let Some(sample) = &mut a.sample {
                next = sample(host, *now, &mut a.effects)?;
                if next.is_some_and(|t| t <= *now) {
                    return Err("request an animation deadline after the sample time".into());
                }
                Effects::Indexed(&a.effects)
            } else {
                let (_, rows) = host.presentation_offsets().unwrap_or_default();
                Effects::rows(rows, &mut a.effects)
            };
            Some(effects)
        } else {
            None
        };
        let (mut painted, text) = match (effects, view.as_deref_mut()) {
            #[cfg(all(windows, feature = "directwrite"))]
            (
                effects,
                Some(Viewport {
                    labels: Some(labels),
                    ..
                }),
            ) => {
                commands.clear();
                labels.grid = display::frame::Grid::new(host.size(), dest);
                let painted = host.stage_native_layers::<HARDWARE>(
                    pixels,
                    labels,
                    COLLECT.then_some(&mut commands),
                    |id| effects.as_ref().map_or_else(Effect::default, |e| e.get(id)),
                );
                let pending = std::mem::take(&mut labels.pending);
                labels.check()?;
                (
                    painted,
                    TextLayer {
                        labels: (!pending.is_empty()).then(|| pending.into()),
                    },
                )
            }
            (Some(effects), _) => (
                host.stage_layers::<HARDWARE>(pixels, &mut commands, |id| effects.get(id)),
                TextLayer::default(),
            ),
            (None, _) => (
                host.stage_static_layers::<HARDWARE>(
                    pixels,
                    batch.is_some().then_some(&mut commands),
                ),
                TextLayer::default(),
            ),
        };
        #[cfg(feature = "fields")]
        if let Some(v) = view.as_deref_mut() {
            field::follow(v, host, &painted.controls)?;
        }
        #[cfg(feature = "fields")]
        let mounted = |node| {
            view.as_ref().is_some_and(|v| {
                v.entries
                    .iter()
                    .flatten()
                    .any(|entry| entry.matches(host, node))
            })
        };
        #[cfg(feature = "paired-fields")]
        if C::INPUTS == 2 {
            let mut areas = painted
                .controls
                .iter()
                .filter(|control| mounted(control.node))
                .map(|control| control.rect.intersect(control.clip));
            if let (Some(first), Some(second)) = (areas.next(), areas.next()) {
                if !first.intersect(second).is_empty() {
                    return Err("place native inputs in separate rectangles".into());
                }
            }
        }
        if !painted.has_only_readonly_rows()
            && painted.controls.iter().any(|control| {
                #[cfg(feature = "fields")]
                if mounted(control.node) || field::hidden(host.snapshot(), control.node) {
                    return false;
                }
                host.snapshot()
                    .item(control.node)
                    .is_some_and(|item| item.node.flags & exact_scene::flag::EDITABLE != 0)
            })
        {
            return Err(
                "this Windows trial has no text services yet; use a page without fields".into(),
            );
        }
        let (frame, quads) = show(painted.frame, commands, dest, text.clone())?;
        if let Some(v) = view.as_mut() {
            let revision = host.snapshot().header.revision;
            // Focus ink alone must not cancel a button-up already in the queue.
            let changed = v.revision != revision
                || host.presented().is_none_or(|old| {
                    old.controls != painted.controls || old.scrollers != painted.scrollers
                });
            // Rows can move under the cursor while the list itself stays put.
            let same_port = std::mem::take(&mut v.sampled)
                && host.presented().is_some_and(|old| {
                    let ([a], [b]) = (&old.scrollers[..], &painted.scrollers[..]) else {
                        return false;
                    };
                    a.node == b.node
                        && a.port == b.port
                        && a.content == b.content
                        && a.offset != b.offset
                });
            #[cfg(all(windows, feature = "directwrite"))]
            if let Some(labels) = &mut v.labels {
                labels.shown = labels.grid;
            }
            v.text = text;
            v.publish(changed, same_port);
            #[cfg(feature = "button-access")]
            v.publish_buttons(host, &painted.controls);
            v.revision = revision;
        }
        if let Some(current) = batch.as_deref_mut() {
            let previous = std::mem::replace(current, quads);
            if let Some((a, _)) = animation.as_mut() {
                a.pending = previous;
                a.next = next;
            } else if let Some(v) = view.as_mut() {
                v.pending = previous;
            }
        }
        painted.frame = frame;
        let retired = host.present_recycling(painted)?;
        if retired.capacity() <= limit {
            *spare = retired;
        }
    }
    if let Some((a, _)) = animation {
        a.projected = revision;
    }
    Ok(true)
}
