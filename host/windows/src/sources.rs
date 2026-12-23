//! What the embedding gives one window.
use super::*;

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
    /// Link data sources and host facts even when the plan declares no request.
    const DATA: bool = false;
    /// Whether this provider answers an app function the plan calls.
    fn answers(&self, name: &str) -> bool {
        Self::NAMES.contains(&name)
    }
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
    /// The pictures and drawings packed with the plan.
    #[cfg(feature = "artwork")]
    fn artwork(&self) -> Option<&Arc<Artwork>> {
        None
    }
    /// The embedding presents one permanent native input or textarea.
    #[cfg(feature = "fields")]
    const SINGLE_INPUT: bool = false;
    /// Number of permanent native editors. Two requires paired-fields.
    #[cfg(feature = "fields")]
    const INPUTS: usize = Self::SINGLE_INPUT as usize;
    /// Show any number of fields and edit the focused one. Leave INPUTS at zero.
    #[cfg(feature = "forms")]
    const FORMS: bool = false;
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
    /// Carry the plan's HTTP requests. A worker calls `wake` when the window
    /// has something to do.
    #[cfg(feature = "storage")]
    fn http(
        &self,
        _plan: &Plan,
        _wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Option<Box<dyn crate::Http>>, String> {
        Ok(None)
    }
    /// Whether [`Sources::http`] carries every request of this plan.
    #[cfg(feature = "storage")]
    fn answers_http(&self, _plan: &Plan) -> bool {
        false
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
    /// Open web addresses in the person's browser, and let the app choose light
    /// or dark. The embedding's links must admit `openURL`.
    #[cfg(feature = "outside")]
    const OUTSIDE: bool = false;
    /// Allow an application with a chosen-document write grant to export text.
    #[cfg(feature = "text-export")]
    const TEXT_EXPORT: bool = false;
}

impl Sources for () {
    const NAMES: &'static [&'static str] = &[];
}
