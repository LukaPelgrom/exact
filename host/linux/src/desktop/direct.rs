use super::*;
use crate::Rect;
use std::{
    io::Write,
    os::unix::net::UnixStream,
    sync::Arc,
    task::{Context, Poll, Wake, Waker},
};
mod access;
mod display;
mod first;
pub(super) use first::First;
mod interaction;
mod keyboard;
mod paint;
#[cfg(test)]
mod tests;
use interaction::{Editor, Hit, Placed};
const ONE: u32 = 120;

struct Signal(UnixStream);
impl Wake for Signal {
    fn wake(self: Arc<Self>) {
        let _ = (&self.0).write(&[1]);
    }
}

pub(super) fn run(
    connection: wayland_client::Connection,
    name: &str,
    options: Options,
    launch: impl FnOnce(text::Font, worker::Channels) -> Result<(), String> + Send + 'static,
) -> Result<(), String> {
    let (wake, woken) = UnixStream::pair().map_err(|e| e.to_string())?;
    for fd in [&wake, &woken] {
        fd.set_nonblocking(true).map_err(|e| e.to_string())?;
    }
    let waker = Arc::new(Signal(wake)).into();
    let (input, events) = mpsc::channel();
    let (frames, pages) = unbounded();
    let font = text::Font {
        row: 34.,
        round: true,
        description: "Sans 10".into(),
    };
    let channels = worker::Channels {
        scale: 1,
        drain_on_close: options.drain_on_close,
        system: Default::default(),
        entry: options.entry,
        frames,
        input: input.clone(),
        events,
    };
    let (go, ready) = mpsc::sync_channel(1);
    let defer = options.first.is_some();
    let mut host = Model {
        bridge: None,
        name: name.to_owned(),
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
        ack: None,
        frame: Frame::default(),
        held: None,
        ground: None,
        focused: None,
        handoff: None,
        pending: None,
        keyboard: None,
        editor: None,
        serial: 0,
        touch: None,
        thumb: None,
        keyboard_focus: false,
        offsets: HashMap::new(),
        placed: Vec::new(),
        labels: RefCell::default(),
    };
    let task = thread::spawn(move || {
        if defer && ready.recv().is_err() {
            return Ok(());
        }
        launch(font, channels)
    });
    let result = display::run(connection, &mut host, name);
    let _ = host.input.send(Action::End);
    drop(host);
    let worker = task.join().map_err(|_| "application thread panicked")?;
    result.and(worker)
}

struct Model {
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
    ack: Option<u64>,
    frame: Frame,
    held: Option<Hit>,
    focused: Option<Hit>,
    pending: Option<(Target, usize)>,
    handoff: Option<Arc<std::sync::OnceLock<Option<Target>>>>,
    keyboard: Option<keyboard::Keyboard>,
    editor: Option<Editor>,
    serial: u64,
    touch: Option<(i32, f32, f32)>,
    thumb: Option<(Target, f32)>,
    keyboard_focus: bool,
    offsets: HashMap<Target, f64>,
    placed: Vec<Placed>,
    labels: RefCell<Vec<Option<paint::Slot>>>,
    ground: Option<Background>,
}
impl Model {
    fn resize(&mut self, w: u32, h: u32, scale: u32) -> Result<(), String> {
        let dims = (
            if w == 0 { self.viewport.0.max(1) } else { w },
            if h == 0 { self.viewport.1.max(1) } else { h },
        );
        let dims = if self.viewport == (0, 0) {
            (if w == 0 { 800 } else { w }, if h == 0 { 600 } else { h })
        } else {
            dims
        };
        worker::dimensions(dims.0 as i32, dims.1 as i32)?;
        if scale != self.scale {
            self.labels.borrow_mut().clear();
            self.scale = scale;
            self.dirty |= self.frame.size != (0, 0);
        }
        if self.viewport != dims {
            self.viewport = dims;
            self.dirty |= self.go.is_some();
            self.input
                .send(Action::Size(dims.0 as i32, dims.1 as i32))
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
            self.ground = Some(bg);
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
        if let Some(id) = self.ack.take() {
            self.input
                .send(Action::Presented(id))
                .map_err(|_| "worker stopped")?;
            self.waker.wake_by_ref();
        }
        self.publish_access();
        self.dirty = false;
        Ok(())
    }
    fn publish_access(&mut self) {
        if self.first.is_none() {
            let mut bridge = self
                .bridge
                .take()
                .unwrap_or_else(|| access::Bridge::new(&self.name, self.waker.clone()));
            bridge.publish(self);
            self.bridge = Some(bridge);
        }
    }
}

pub(super) fn supports(p: &exact_plan::Plan) -> bool {
    use exact_schema::NodeType;
    p.router.is_none()
        && p.routes.is_empty()
        && p.timers.is_empty()
        && p.keyframes.is_empty()
        && p.nodes.iter().all(|n| {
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
                Some(
                    NodeType::View
                        | NodeType::Text
                        | NodeType::Pressable
                        | NodeType::TextInput
                        | NodeType::List
                )
            )
        })
}
