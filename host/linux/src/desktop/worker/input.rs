use super::*;

use exact_core_plan::lists::program::{RowKey, Snapshot, Visit};

pub(in crate::desktop) struct Port {
    pub extent: (i32, i32),
    pub hide_bars: bool,
    pub joins_press: bool,
    pub quiet: Option<(f64, f64)>,
    pub rows: Option<(i32, i32)>,
    pub program: Option<Snapshot>,
    pub snap: [scroll::Stops; 2],
}

#[derive(Default)]
pub(in crate::desktop) struct Interactions {
    pub(in crate::desktop) routed: bool,
    pub(in crate::desktop) reorder: bool,
    pub(in crate::desktop) first: Option<Action>,
}

#[derive(Default)]
pub(super) struct Visits {
    pub(super) rows: Visit,
    serial: u64,
    pub(super) page: u64,
    pub(super) active: u64,
}

impl Visits {
    // Resolve after the frame queue drains. A press from a superseded
    // list must not follow a target into the next data set.
    pub(super) fn validate(
        &self,
        engine: &exact_core_engine::CoreEngine,
        mut action: Action,
    ) -> Action {
        let current = |data: &Snapshot| self.rows.current(data, |name| engine.slot_by_name(name));
        match &mut action {
            Action::Jump(request) => {
                request.key = current(&request.data)
                    .and_then(|items| request.data.row_key(items.get(request.index)?));
            }
            Action::RowPress(t, data) if current(data).is_some() => return Action::Press(*t),
            _ => {}
        }
        action
    }

    pub(super) fn change(&mut self, new_page: bool, modal: bool) {
        if new_page {
            if self.page != 0 {
                self.rows = Visit::default();
            }
            self.serial += 1;
            self.page = self.serial;
        }
        self.active = if modal {
            self.serial += 1;
            self.serial
        } else {
            self.page
        };
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(in crate::desktop) struct Target {
    pub visit: u64,
    pub node: u32,
    pub generation: u32,
}

#[derive(Clone, Copy, Default)]
pub(in crate::desktop) struct Receipt {
    pub id: u64,
    pub deliveries: u64,
    #[cfg(feature = "world-trial")]
    pub canvas: Option<world::Key>,
    pub(super) hold: Option<(Target, u64)>,
}

impl Receipt {
    pub fn accepts(self, target: Target, origin: u64) -> bool {
        origin == self.id || self.hold == Some((target, origin))
    }
}

pub(in crate::desktop) struct Jump {
    pub owner: Target,
    pub positions: [Option<exact_engine_api::ScrollPosition>; 2],
    pub data: Snapshot,
    pub index: usize,
    pub key: Option<RowKey>,
    pub completion: std::sync::Arc<std::sync::OnceLock<Option<Target>>>,
}

impl Action {
    pub(super) fn activates(&self) -> bool {
        matches!(
            self,
            Action::Press(_) | Action::Menu(..) | Action::Back(_) | Action::Jump(_)
        )
    }
}

pub(in crate::desktop) enum Action {
    Jump(Box<Jump>),
    #[cfg(feature = "signed-live")]
    Live(Update),
    #[cfg(feature = "activities")]
    Activity(activity::Event),
    #[cfg(feature = "providers")]
    Child(Target, views::Message),
    #[cfg(feature = "transfers")]
    Transfer(Box<drag::Event>),
    #[cfg(feature = "world-trial")]
    Canvas(world::Event),
    #[cfg(feature = "reader-trial")]
    Approve(Box<reader::Grant>, futures_channel::oneshot::Sender<bool>),
    #[cfg(feature = "reader-trial")]
    Measured(Box<reader::Measurement>),
    #[cfg(feature = "guest-trial")]
    Message(Box<reader::Message>),
    #[cfg(feature = "commands")]
    Active(bool),
    #[cfg(feature = "commands")]
    Open(u64, String),
    Presented(u64),
    Appearance(appearance::System),
    Image(String, u64, Option<api::Raster>),
    Wake,
    #[cfg(feature = "origin")]
    Retry(u64),
    #[cfg(feature = "origin")]
    WriterReleased,
    Size(i32, i32),
    #[cfg(all(feature = "canvas-trial", exact_canvas_draw))]
    CanvasSize(canvas::WindowSample),
    Back(u64),
    Scroll(Target, exact_engine_api::ScrollPosition),
    Window(Target, [exact_engine_api::ScrollPosition; 2]),
    Press(Target),
    RowPress(Target, Snapshot),
    #[cfg(all(feature = "commands", feature = "origin"))]
    Link(Target, origin::links::Request),
    Menu(Target, Box<layers::Command>),
    Dismiss(u64, u64, usize),
    #[cfg(feature = "commands")]
    Files(Box<forms::files::Request>),
    #[cfg(feature = "commands")]
    Pick(Target, Arc<Picker>, String),
    #[cfg(feature = "commands")]
    Choose(Target, u64, Box<exact_core_engine::forms::Choice>),
    #[cfg(feature = "commands")]
    Control(Target, exact_core_engine::forms::ControlEdit),
    #[cfg(feature = "commands")]
    Command(Target, Option<commands::Chord>),
    Submit(Target, u64),
    Hover(Target, bool),
    Height(Target, Box<height::Event>),
    Gesture(Target, u64, exact_motion::gesture::GestureCommitKind),
    #[cfg(all(feature = "canvas-trial", exact_canvas_draw))]
    FieldKey(Target, String),
    #[cfg(feature = "origin")]
    Change(Target, String),
    Editor(Target, u64, bool),
    Edit(Target, u64, String),
    RefreshField(Target),
    End,
}

// A drawing reload opens another session in the same process. Retire this
// window's pipe watch with it so no reader waits on behalf of a closed window.
pub(in crate::desktop) fn watch_parent(
    fd: std::os::fd::RawFd,
    quit: futures_channel::mpsc::UnboundedSender<Result<(), String>>,
) -> glib::Source {
    use glib::IOCondition;
    glib::source::unix_fd_source_new(
        fd,
        IOCondition::IN | IOCondition::HUP | IOCondition::ERR,
        None,
        glib::Priority::DEFAULT,
        move |_, _| {
            let _ = quit.unbounded_send(Ok(()));
            glib::ControlFlow::Break
        },
    )
}

#[cfg(feature = "commands")]
use {exact_core_engine::forms::Picker, std::sync::Arc};

// A draft survives unrelated paints. Removing or replacing a field retires
// its identity even if a later frame restores exactly the same value.
#[cfg(feature = "commands")]
#[derive(Default)]
pub(super) struct Pickers(HashMap<Target, Arc<Picker>>);

#[cfg(feature = "commands")]
impl Pickers {
    pub(super) fn stage(&mut self, mut controls: Vec<Control>, active: u64) -> Vec<Control> {
        let previous = std::mem::take(&mut self.0);
        for c in &mut controls {
            let Some(picker) = &mut c.picker else {
                continue;
            };
            if c.target.visit != active || !c.enabled || c.hidden || picker.read_only {
                c.enabled = false;
                continue;
            }
            if let Some(old) = previous.get(&c.target).filter(|old| *old == picker) {
                *picker = old.clone();
            }
            self.0.insert(c.target, picker.clone());
        }
        controls
    }

    pub(super) fn current(&self, target: Target, picker: &Arc<Picker>) -> bool {
        self.0
            .get(&target)
            .is_some_and(|current| Arc::ptr_eq(current, picker))
    }

    pub(super) fn take(
        &mut self,
        target: Target,
        picker: &Arc<Picker>,
        text: &str,
        engine: &exact_core_engine::CoreEngine,
    ) -> bool {
        if !self.current(target, picker) {
            return false;
        }
        self.0.remove(&target);
        picker.value != text
            && picker.accepts(text)
            && engine.picker(target.node).as_ref() == Some(picker)
    }
}

pub(super) fn intercept_press(
    surface: &Surface<'_>,
    t: Target,
    _host: &impl Backend,
    open_web: &dyn Fn(String),
) -> bool {
    let Some(meta) = surface.view.companion.nodes.get(&t.node) else {
        return false;
    };
    if meta.popover.is_some() {
        return true;
    }
    let Some(url) = meta.href.as_deref() else {
        return false;
    };
    #[cfg(all(feature = "commands", feature = "origin"))]
    if surface.collection_modal.is_some() {
        return true;
    }
    if meta.has_press || !api::web_link(url) {
        return false;
    }
    #[cfg(feature = "reader-trial")]
    if _host.provider().documents().is_some() {
        return true;
    }
    #[cfg(feature = "showcase")]
    if _host.provider().regions().is_some() {
        return true;
    }
    open_web(url.to_owned());
    true
}
