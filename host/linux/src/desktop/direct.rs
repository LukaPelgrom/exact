use super::*;
use crate::Rect;
use std::{
    io::Write,
    os::unix::net::UnixStream,
    sync::Arc,
    task::{Context, Poll, Wake, Waker},
};
mod access;
mod composition;
mod display;
pub(super) use display::prepare;
pub(super) use exact_core_plan::lists::program::Opening as First;
mod interaction;
mod keyboard;
mod paint;
#[cfg(test)]
mod tests;
use interaction::{Editor, Hit, Placed};
const ONE: u32 = 120;
const LINE_HEIGHT: i32 = 34;

struct Signal(UnixStream);
impl Wake for Signal {
    fn wake(self: Arc<Self>) {
        let _ = (&self.0).write(&[1]);
    }
}

pub(super) fn font() -> text::Font {
    text::Font {
        row: LINE_HEIGHT as f32,
        round: true,
        theme: None,
    }
}

// A direct window has no GTK main loop. Serialize desktop requests off
// the application worker and start the pool only on the first activation.
fn web_links() -> impl Fn(String) + Send {
    use gtk4::gio::{AppInfo, AppLaunchContext};
    let pool = std::cell::LazyCell::new(|| glib::ThreadPool::shared(Some(1)));
    move |url| {
        let open = move || {
            if let Err(error) = AppInfo::launch_default_for_uri(&url, AppLaunchContext::NONE) {
                eprintln!("Could not open link: {error}");
            }
        };
        let queue = pool.as_ref().map_err(Clone::clone);
        if let Err(error) = queue.and_then(|p| p.push(open)) {
            eprintln!("Could not open link: {error}");
        }
    }
}

pub(super) fn run(
    display: display::Display,
    name: &str,
    mut options: Options,
    launch: impl FnOnce(text::Font, worker::Channels) -> Result<(), String> + Send + 'static,
) -> Result<(), String> {
    let (wake, woken) = UnixStream::pair().map_err(|e| e.to_string())?;
    for fd in [&wake, &woken] {
        fd.set_nonblocking(true).map_err(|e| e.to_string())?;
    }
    let waker = Arc::new(Signal(wake)).into();
    let (input, events) = mpsc::channel();
    let (frames, pages) = unbounded();
    let channels = worker::Channels {
        opening: options.first.as_mut().and_then(First::take_handoff),
        open_web: Box::new(web_links()),
        scale: 1,
        drain_on_close: options.drain_on_close,
        system: Default::default(),
        entry: options.entry,
        #[cfg(feature = "commands")]
        commands: false,
        #[cfg(feature = "commands")]
        port: None,
        frames,
        input: input.clone(),
        events,
    };
    let (go, ready) = mpsc::sync_channel(1);
    let defer = options.first.as_ref().is_some_and(|s| !s.table.live);
    let mut host = Model {
        bridge: None,
        name: name.to_owned(),
        #[cfg(feature = "wayland-routes")]
        routed: options.routed,
        first: options.first,
        go: defer.then_some(go),
        delayed: Vec::new(),
        pages,
        input,
        woken,
        waker,
        viewport: (0, 0),
        scale: ONE,
        dirty: false,
        passive_scroll: false,
        ack: None,
        frame: Frame::default(),
        held: None,
        ground: paint::Ground::Solid([255; 4]),
        ground_revision: 0,
        focused: None,
        handoff: None,
        pending: None,
        keyboard: None,
        editor: None,
        suspended: None,
        drafts: HashMap::new(),
        window_active: false,
        serial: 0,
        touch: None,
        thumb: None,
        keyboard_focus: false,
        offsets: HashMap::new(),
        placed: Vec::new(),
        labels: RefCell::default(),
        fields: RefCell::default(),
    };
    let task = thread::spawn(move || {
        if defer && ready.recv().is_err() {
            return Ok(());
        }
        launch(font(), channels)
    });
    let app_id = options.direct_id.as_deref().unwrap_or(name);
    let result = display::run(display, &mut host, app_id, options.text_input);
    let _ = host.input.send(Action::End);
    drop(host);
    let worker = task.join().map_err(|_| "application thread panicked")?;
    result.and(worker)
}

struct Model {
    #[cfg(feature = "wayland-routes")]
    routed: bool,
    bridge: Option<access::Bridge>,
    name: String,
    first: Option<First>,
    go: Option<mpsc::SyncSender<()>>,
    delayed: Vec<display::Input>,
    pages: futures_channel::mpsc::UnboundedReceiver<Result<Frame, String>>,
    input: Sender<Action>,
    woken: UnixStream,
    waker: Waker,
    viewport: (u32, u32),
    scale: u32,
    dirty: bool,
    passive_scroll: bool,
    ack: Option<u64>,
    frame: Frame,
    held: Option<Hit>,
    focused: Option<Hit>,
    pending: Option<(Target, usize)>,
    handoff: Option<Arc<std::sync::OnceLock<Option<Target>>>>,
    keyboard: Option<keyboard::Keyboard>,
    editor: Option<Editor>,
    suspended: Option<Target>,
    drafts: HashMap<Target, Editor>,
    window_active: bool,
    serial: u64,
    touch: Option<(i32, display::Contact)>,
    thumb: Option<(Target, f32)>,
    keyboard_focus: bool,
    offsets: HashMap<Target, f64>,
    placed: Vec<Placed>,
    labels: RefCell<Vec<Option<paint::Slot>>>,
    fields: RefCell<HashMap<Target, paint::Field>>,
    ground: paint::Ground,
    ground_revision: u64,
}
impl Model {
    fn bar_height(&self) -> i32 {
        #[cfg(feature = "wayland-routes")]
        if self.routed {
            return LINE_HEIGHT.min(self.viewport.1.saturating_sub(1) as i32);
        }
        0
    }

    fn back_button(&self) -> Option<(Hit, Rect)> {
        #[cfg(feature = "wayland-routes")]
        if let Some(visit) = self.frame.back {
            let rect = Rect::new(0, 0, (self.viewport.0 as i32).min(80), self.bar_height());
            return (!rect.is_empty()).then_some((Hit::Back(visit), rect));
        }
        None
    }

    fn resize(&mut self, w: u32, h: u32, scale: u32) -> Result<(), String> {
        let (old_w, old_h) = match self.viewport {
            (0, 0) => (800, 600),
            size => size,
        };
        let width = if w == 0 { old_w } else { w } as i32;
        let height = if h == 0 { old_h } else { h } as i32;
        let dims = worker::dimensions(width, height)?;
        self.passive_scroll = false;
        if refresh_labels(self.scale, scale, self.viewport != dims) {
            self.labels.borrow_mut().clear();
        }
        if scale != self.scale {
            self.scale = scale;
            self.dirty |= self.frame.size != (0, 0);
        }
        if self.viewport != dims {
            self.viewport = dims;
            self.dirty |= self.first.is_some();
            self.input
                .send(Action::Size(width, height - self.bar_height()))
                .map_err(|_| "app stopped")?;
        }
        self.physical().map(|_| ())
    }
    fn physical(&self) -> Result<(u32, u32), String> {
        let px = |n: u32| {
            i32::try_from((n as u64 * self.scale as u64).div_ceil(ONE as u64)).unwrap_or(-1)
        };
        worker::dimensions(px(self.viewport.0), px(self.viewport.1))
    }
    fn receive(&mut self) -> Result<(), String> {
        self.accessibility();
        if self.ack.is_some() || self.go.is_some() {
            return Ok(());
        }
        let mut context = Context::from_waker(&self.waker);
        let mut page = match self.pages.poll_next_unpin(&mut context) {
            Poll::Pending => return Ok(()),
            Poll::Ready(None) => return Err("worker exited".into()),
            Poll::Ready(Some(page)) => page?,
        };
        if let Some(bg) = page.background.take() {
            self.ground = paint::Ground::new(bg, page.size)?;
            self.ground_revision += 1;
        }
        self.ack = Some(page.receipt.id);
        self.first = None;
        self.accept(page);
        self.dirty = true;
        Ok(())
    }
    fn present(&mut self) -> Result<(), String> {
        if let Some(go) = self.go.take() {
            go.send(()).map_err(|_| "worker exited before launch")?;
            self.waker.wake_by_ref();
        }
        let passive = std::mem::take(&mut self.passive_scroll) && self.ack.is_none();
        if let Some(id) = self.ack.take() {
            self.input
                .send(Action::Presented(id))
                .map_err(|_| "worker stopped")?;
            self.waker.wake_by_ref();
        }
        self.publish_access(passive);
        self.dirty = false;
        Ok(())
    }
    fn publish_access(&mut self, passive: bool) {
        if self.first.is_none() {
            let mut bridge = self.bridge.take().unwrap_or_else(|| {
                access::Bridge::new(&self.name, self.waker.clone(), self.window_active)
            });
            bridge.publish(self, passive);
            self.bridge = Some(bridge);
        }
    }
}

pub(super) fn requested(dev: bool) -> bool {
    !dev && std::env::var_os("EXACT_WAYLAND").is_some_and(|s| s == "direct")
}

pub(super) fn try_root<const MOTION: bool>(entry: &LaunchUrl, dev: bool) -> bool {
    !MOTION && entry.url() == "/" && requested(dev)
}

impl Options {
    pub(super) fn prepare_direct(&mut self, p: &exact_plan::Plan, app_id: &str) {
        let enabled = supports(p);
        #[cfg(feature = "wayland-routes")]
        {
            self.routed = p.router.is_some();
        }
        #[cfg(feature = "commands")]
        let enabled = enabled && self.commands.is_none() && self.member.is_none();
        self.direct_id = enabled.then(|| app_id.to_owned());
        self.text_input = enabled
            && p.nodes
                .iter()
                .any(|n| n.node_type == exact_schema::NodeType::TextInput as u8);
    }
}

fn supports(p: &exact_plan::Plan) -> bool {
    use exact_schema::{NodeType, PropId};
    let navigation = match p.router {
        None => p.routes.is_empty(),
        Some(_) => cfg!(feature = "wayland-routes"),
    };
    navigation
        && p.timers.is_empty()
        && p.keyframes.is_empty()
        && !entry::may_show_dialog(p)
        && p.nodes.iter().all(|n| {
            if n.node_type == NodeType::TextInput as u8 {
                // Only ordinary single-line editors may share surrounding text.
                return n.bindings.iter().all(|id| {
                    let b = p.binding(id);
                    if b.kind != exact_plan::BindingKind::Prop {
                        return true;
                    }
                    match PropId::from_wire(b.id) {
                        Some(PropId::Type) => {
                            exact_core_plan::literal_value(p, &b)
                                .as_ref()
                                .and_then(|v| v.as_str())
                                == Some("text")
                        }
                        Some(
                            PropId::SemanticTag
                            | PropId::Editable
                            | PropId::Autocomplete
                            | PropId::Maxlength
                            | PropId::InputMode
                            | PropId::Autofocus
                            | PropId::Autocorrect
                            | PropId::Spellcheck
                            | PropId::Autocapitalize
                            | PropId::TextReplacement
                            | PropId::EnterKeyHint,
                        ) => false,
                        _ => true,
                    }
                });
            }
            if n.node_type == NodeType::Control as u8 {
                return n.bindings.iter().any(|id| {
                    let b = p.binding(id);
                    b.kind == exact_plan::BindingKind::Prop
                        && b.id == exact_schema::PropId::Type as u16
                        && exact_core_plan::literal_value(p, &b)
                            .as_ref()
                            .and_then(|v| v.as_str())
                            == Some("button")
                });
            }
            matches!(
                NodeType::from_wire(n.node_type),
                Some(NodeType::View | NodeType::Text | NodeType::Pressable | NodeType::List)
            )
        })
}

// Cairo scales the logical viewport to a whole-pixel buffer. At a
// fractional scale, rounding that buffer changes Pango's transform.
fn refresh_labels(old: u32, scale: u32, resized: bool) -> bool {
    old != scale || (resized && scale % ONE != 0)
}
