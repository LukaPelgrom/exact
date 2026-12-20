//! Windows presentation trial (LLP 1197 D1 and D4). One engine per window.
use display::host::ExactApp;
pub use display::paint::{Effect, Quad};
pub use display::{Answer, Calls, Frame, Held, Host};
#[cfg(feature = "player")]
pub use display::{AudioEvent, AudioTrack};
/// An off-thread interpreter for packaged TypeScript functions.
#[cfg(feature = "script")]
pub type Script = display::worker::Worker<false>;
use exact_core_plan::{vocab::NodeType, Links, StyleColumn};
use exact_plan::Plan;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};
use std::{collections::HashMap, time::Duration};

#[cfg(all(windows, any(feature = "files", feature = "player", feature = "chat")))]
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
#[cfg(windows)]
mod win32;
#[cfg(all(windows, any(feature = "files", feature = "player", feature = "chat")))]
pub use choose::choose;
#[cfg(all(windows, feature = "quads"))]
pub use win32::run_animated;
#[cfg(windows)]
pub use win32::{run, run_program, run_with_calls, with_window};

#[cfg(all(windows, feature = "directwrite"))]
mod labels;
#[cfg(all(windows, feature = "directwrite", feature = "quads"))]
pub use labels::hardware::DeviceText;
#[cfg(all(windows, feature = "directwrite"))]
pub use labels::{Labels, Measurer as LabelMeasurer, Style as LabelStyle};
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

/// Read the selected regular file once, including a bound on concurrent growth.
#[cfg(any(feature = "script-file", feature = "player"))]
pub fn snapshot(path: &std::path::Path, limit: u64, too_large: &str) -> Result<Vec<u8>, String> {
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
        return Err(too_large.into());
    }
    let mut bytes = Vec::new();
    file.take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > limit {
        return Err(too_large.into());
    }
    Ok(bytes)
}

#[cfg(feature = "player")]
pub struct AudioFile {
    pub mime: &'static str,
    pub bytes: Box<[u8]>,
}

/// A window can play only these snapshots, addressed by opaque source IDs.
#[cfg(feature = "player")]
pub type AudioFiles = Arc<HashMap<String, AudioFile>>;

/// The packaged application supplies both the provider and its allowed sources.
pub trait Sources: Calls + Send + std::panic::UnwindSafe + 'static {
    /// Open a confirmed folder in a new window. Runs on a worker thread.
    #[cfg(feature = "folder-drop")]
    const OPEN_FOLDER: Option<fn(&std::path::Path) -> Result<(), String>> = None;
    const NAMES: &'static [&'static str];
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
    /// Publish play and pause for this window in the system media panel.
    /// Requires MEDIA_KEYS. Other apps can observe playback status.
    #[cfg(feature = "player")]
    const SYSTEM_PLAYBACK: bool = false;
    #[cfg(feature = "player")]
    fn audio(&self) -> Option<&AudioFiles> {
        None
    }
    /// The packaged application's app.json, supplied by the embedding.
    #[cfg(feature = "copy-text")]
    const MANIFEST: Option<&'static str> = None;
    /// Allow an application with a chosen-document write grant to export text.
    #[cfg(feature = "text-export")]
    const TEXT_EXPORT: bool = false;
}

impl Sources for () {
    const NAMES: &'static [&'static str] = &[];
}

#[cfg(feature = "loopback")]
pub struct LocalGet {
    pub url: String,
    pub manifest: String,
}

#[cfg(feature = "loopback")]
impl Calls for LocalGet {
    fn call(&mut self, source: &str, args: &[exact_plan::Value], answer: Answer) {
        ().call(source, args, answer);
    }
}

#[cfg(feature = "loopback")]
impl Sources for LocalGet {
    const NAMES: &'static [&'static str] = &[];
    fn local_get(&self) -> Option<&LocalGet> {
        Some(self)
    }
}

/// A permanent editor, a catalogue GET and a separate JSON submission on the same origin.
#[cfg(feature = "local-form")]
pub struct LocalForm {
    pub read: LocalGet,
    pub post: String,
}

#[cfg(feature = "local-form")]
impl Calls for LocalForm {
    fn call(&mut self, source: &str, args: &[exact_plan::Value], answer: Answer) {
        ().call(source, args, answer);
    }
}

#[cfg(feature = "local-form")]
impl Sources for LocalForm {
    const NAMES: &'static [&'static str] = &[];
    const SINGLE_INPUT: bool = true;
    fn local_get(&self) -> Option<&LocalGet> {
        Some(&self.read)
    }
    fn local_post(&self) -> Option<&str> {
        Some(&self.post)
    }
}

#[cfg(feature = "loopback")]
impl LocalGet {
    fn admit(&self, plan: &Plan, mut post: Option<&str>) -> Result<(), String> {
        let origin = display::Loopback::origin(&self.url)?;
        let mut get = Some(self.url.as_str());
        for row in plan.fetches.iter() {
            let source = plan
                .sources
                .get(row.source.0 as usize)
                .ok_or("missing loopback source")?;
            let url = plan.str(row.url);
            let valid = match plan.str(row.method) {
                "GET" => {
                    get.take() == Some(url)
                        && plan.str(row.body).is_empty()
                        && row.params.is_empty()
                }
                "POST" if cfg!(feature = "local-form") => {
                    post.take() == Some(url)
                        && url != self.url
                        && display::Loopback::origin(url)? == origin
                        && plan.str(row.body) == "json"
                        && !row.params.is_empty()
                }
                _ => false,
            };
            if !valid
                || plan.str(row.origin) == Plan::SERVING_ORIGIN
                || !row.headers.is_empty()
                || plan.resources.iter().any(|r| r.source == source.name)
            {
                return Err("use a fixed loopback GET or JSON POST from a button action".into());
            }
        }
        if get.is_some() || post.is_some() {
            return Err("declare each packaged loopback operation once".into());
        }
        let manifest: serde_json::Value =
            serde_json::from_str(&self.manifest).map_err(|e| format!("app.json: {e}"))?;
        let grant = format!("net.fetch {origin}");
        if !manifest["grants"]
            .as_array()
            .is_some_and(|grants| grants.iter().any(|g| g == &grant))
        {
            return Err(format!("add {grant} to app.json"));
        }
        Ok(())
    }
}

/// Only checked plans can reach CreateWindowExW. The loose-plan runner has
/// no application functions, network, picture loader or native editor.
pub struct Program {
    app: Arc<ExactApp>,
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
        let plan = Plan::decode_admitted::<{ LINKS.admitted_tables_mask() }>(bytes)
            .map_err(|e| format!("rebuild with contract build --target windows: {e:?}"))?;
        Self::admit(plan, url)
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
        #[cfg(feature = "picture-preview")]
        let pictures = !C::NAMES.is_empty() && _calls.preview().is_some();
        #[cfg(not(feature = "picture-preview"))]
        let pictures = false;
        let offline = plan.fetches.is_empty();
        if !offline {
            #[cfg(not(feature = "loopback"))]
            return Err("Windows preview has no HTTP carrier".into());
            #[cfg(feature = "loopback")]
            _calls
                .local_get()
                .ok_or("Windows preview has no HTTP carrier")?
                .admit(&plan, _calls.local_post())?;
        }
        let links = if C::NAMES.is_empty() && offline {
            LINKS
        } else if pictures {
            exact_core_link::dynamic_images(StyleColumn::Neutral)
        } else {
            exact_core_link::dynamic(StyleColumn::Neutral)
        };
        #[cfg(feature = "copy-text")]
        let writer = match C::MANIFEST {
            Some(json) if exact_core_plan::clipboard_writer_required(&plan) => {
                let manifest = serde_json::from_str(json).map_err(|e| format!("app.json: {e}"))?;
                exact_core_link::clipboard_writer(&plan, &manifest)?
            }
            _ => false,
        };
        #[cfg(not(feature = "copy-text"))]
        let writer = false;
        let links = links.with_clipboard_writer(writer);
        #[cfg(feature = "player")]
        let mut audio = _calls.audio().is_some();
        #[cfg(feature = "player")]
        let mut video = C::VIDEO && audio && !pictures;
        #[cfg(feature = "player")]
        let links = if audio {
            use exact_core_plan::native_tables::NativeTables;
            Links {
                native: Some(if video {
                    &const {
                        NativeTables::DESKTOP_VIDEO
                            .with_media_time(C::MEDIA_TIME)
                            .with_media_seek(C::MEDIA_SEEK)
                    }
                } else {
                    &const {
                        NativeTables::DESKTOP_AUDIO
                            .with_media_time(C::MEDIA_TIME)
                            .with_media_seek(C::MEDIA_SEEK)
                    }
                }),
                ..links
            }
        } else {
            links
        };
        #[cfg(feature = "text-export")]
        let links = if C::TEXT_EXPORT
            && exact_core_plan::any_command(&plan, |name, n| name == "saveFile" && n == 4)
        {
            use exact_core_plan::native_tables::NativeTables;
            let manifest: serde_json::Value = serde_json::from_str(C::MANIFEST.unwrap_or("{}"))
                .map_err(|e| format!("app.json: {e}"))?;
            if !manifest["grants"]
                .as_array()
                .is_some_and(|grants| grants.iter().any(|g| g == "fs.write doc:/"))
            {
                return Err(
                    "saveFile with text requires the fs.write doc:/ grant in app.json".into(),
                );
            }
            let tables = &const { NativeTables::DYNAMIC.with_text_export() };
            #[cfg(feature = "player")]
            let tables = if audio {
                &const {
                    NativeTables::DESKTOP_AUDIO
                        .with_media_time(C::MEDIA_TIME)
                        .with_media_seek(C::MEDIA_SEEK)
                        .with_text_export()
                }
            } else {
                tables
            };
            Links {
                native: Some(tables),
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
        if C::SINGLE_INPUT {
            field::admit::single(&plan)?;
        }
        let mut caption = false;
        for node in plan.nodes.iter() {
            use NodeType::*;
            match NodeType::from_wire(node.node_type) {
                Some(View | Text | ScrollView | List | Pressable | Control) => (),
                Some(Image) if pictures => (),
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
                Some(TextInput) if C::SINGLE_INPUT => (),
                Some(TextInput) => return Err("Windows text services are unavailable".into()),
                Some(kind) => return Err(format!("Windows preview cannot display {kind:?}")),
                None => return Err("unknown node type".into()),
            }
        }
        if let Some(name) =
            exact_core_plan::app_source_names(&plan).find(|name| !C::NAMES.contains(name))
        {
            return Err(format!(
                "Windows preview has no application function for {name}"
            ));
        }
        if !plan.modules.is_empty() {
            return Err("Windows preview cannot load native modules".into());
        }
        let mut command = None;
        exact_core_plan::any_command(&plan, |name, arity| match (name, arity) {
            ("focus", 1) | ("preventDefault", 0) | ("scrollIntoView", 4) => false,
            ("scrollIntoView", 7) if cfg!(feature = "list-seek") => false,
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
        admission.require_supported()?;
        Ok(Self {
            app: ExactApp::new(plan),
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
    Up(i32, i32),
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
    input: Input,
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

impl Targets {
    pub fn capture(&self, input: Input) -> Message {
        Message {
            input,
            #[cfg(feature = "fields")]
            field: None,
            #[cfg(all(windows, feature = "copy-text"))]
            press: None,
            #[cfg(all(windows, feature = "text-export"))]
            save: None,
            #[cfg(all(windows, feature = "shortcut-menu"))]
            choice: None,
            window: self.clone(),
            version: self.version.load(Ordering::Acquire),
        }
    }
}

struct Viewport {
    #[cfg(feature = "fields")]
    entry: Option<field::Entry>,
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

impl Viewport {
    fn accept(&self, message: &Message) -> Option<Input> {
        if !Arc::ptr_eq(&message.window.version, &self.targets.version) {
            return None;
        }
        let current = self.targets.version.load(Ordering::Acquire);
        Some(match message.input {
            Input::Wheel(..) if message.version >= self.wheel_since => message.input,
            Input::Down(..)
            | Input::Up(..)
            | Input::Context(..)
            | Input::Wheel(..)
            | Input::Stroke(..)
                if message.version == 0 || message.version != current =>
            {
                Input::Cancel
            }
            input => input,
        })
    }

    fn publish(&mut self, changed: bool, same_port: bool) {
        if changed || self.shown != self.pixels {
            let version = self.targets.version.fetch_add(1, Ordering::Release) + 1;
            if !same_port || self.shown != self.pixels {
                self.wheel_since = version;
            }
        }
        self.shown = self.pixels;
    }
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
        Self::start(&program, calls, pixels, dpi, Targets::default(), wake)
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
        let platform = labels
            .as_ref()
            .map(Labels::platform)
            .unwrap_or_else(|| Box::new(display::font::Measurer));
        #[cfg(not(all(windows, feature = "directwrite")))]
        let platform = Box::new(display::font::Measurer);
        let host = if C::NAMES.is_empty() && program.app.plan().fetches.is_empty() {
            Host::boot_window_measured(
                &program.app,
                (id, &program.url),
                (calls, ()),
                size,
                program.links,
                wake,
                platform,
            )?
        } else {
            let wake = Arc::new(wake);
            let notify = Arc::downgrade(&wake);
            #[cfg(feature = "picture-preview")]
            let pictures = calls.preview().cloned();
            let mut host = Host::boot_window_measured(
                &program.app,
                (id, &program.url),
                (calls, ()),
                size,
                program.links,
                move || wake(),
                platform,
            )?;
            #[cfg(feature = "picture-preview")]
            if let Some(preview) = pictures {
                host.pictures_with(Box::new(move |key| preview.take(key)));
            }
            #[cfg(feature = "loopback")]
            if !program.app.plan().fetches.is_empty() {
                host.loopback_with(program.app.plan())?;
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
        Ok(Self {
            view: Viewport {
                #[cfg(feature = "fields")]
                entry: C::SINGLE_INPUT
                    .then(|| field::Entry::mount(&host))
                    .transpose()?,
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
        #[cfg(feature = "fields")]
        if let (Some(_), Some(event), Some(entry)) =
            (input, message.field, self.view.entry.as_mut())
        {
            entry.deliver(&mut self.host, event, message.version)?;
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
    if (!C::NAMES.is_empty() || cfg!(feature = "loopback")) && !matches!(input, Input::Close) {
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
        Input::Up(px, py) => {
            let (x, y) = position(host, view.as_deref(), px, py);
            host.pointer_up(x, y)?;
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
        Input::FieldFocus(focused) => {
            if let Some(field) = view.as_ref().and_then(|v| v.entry.as_ref()) {
                if field.focused(host) != focused {
                    host.set_focus(focused.then_some(field.node()));
                }
            }
        }
        #[cfg(feature = "fields")]
        Input::FieldTab(shift) => {
            if let Some(field) = view.as_ref().and_then(|v| v.entry.as_ref()) {
                if field.focused(host) {
                    host.stroke(
                        "Tab",
                        Held {
                            shift,
                            ..Held::default()
                        },
                        false,
                    )?;
                }
            }
        }
        // A focused field receives text from its native store, including
        // space and backspace. Let Tab move through the shared focus order.
        #[cfg(feature = "fields")]
        Input::Stroke(key, _, _)
            if key != "Tab"
                && C::SINGLE_INPUT
                && view
                    .as_ref()
                    .and_then(|v| v.entry.as_ref())
                    .is_some_and(|entry| entry.focused(host)) =>
        {
            ()
        }
        Input::Stroke(key, held, repeat) => {
            if host.stroke(key, held, repeat)? != display::After::Stay {
                return Ok(false);
            }
        }
        Input::Close => return Ok(false),
        Input::Expose | Input::Tick => (),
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
                let rows = host
                    .presentation_offsets()
                    .map(|(_, rows)| rows)
                    .unwrap_or_default();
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
            (None, _) if batch.is_some() => (
                host.stage_static_layers::<HARDWARE>(pixels, &mut commands),
                TextLayer::default(),
            ),
            (None, _) => (host.stage_in(pixels, |_, _, _| false), TextLayer::default()),
        };
        if !painted.has_only_readonly_rows()
            && painted.controls.iter().any(|control| {
                #[cfg(feature = "fields")]
                if view
                    .as_ref()
                    .and_then(|v| v.entry.as_ref())
                    .is_some_and(|entry| entry.matches(host, control.node))
                {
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
