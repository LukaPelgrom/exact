//! Visible commands for a window's assistive technology client.
use super::*;
use display::{frame::Grid, paint::Control, Rect};
use exact_scene::{flag, state, Authored, Role};
use std::sync::{Mutex, Weak};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Id {
    session: u64,
    pub(super) node: u32,
    pub(super) generation: u32,
    pub(super) appeared: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Button {
    pub id: Id,
    pub name: String,
    /// Space-separated shortcuts from the presented button's aria-keyshortcuts.
    pub shortcuts: String,
    pub bounds: Rect,
    pub enabled: bool,
    pub focused: bool,
}

#[cfg(feature = "slider")]
pub struct Slider {
    pub id: Id,
    pub name: String,
    pub bounds: Rect,
    pub enabled: bool,
    pub focused: bool,
    pub range: display::host::SliderValue,
}

/// One painted order across both patterns. Keep range values off the button path.
#[derive(Clone, Default, PartialEq)]
pub(super) struct Items {
    pub(super) controls: Arc<[Button]>,
    #[cfg(feature = "slider")]
    ranges: Arc<[(Id, display::host::SliderValue)]>,
}

impl Items {
    fn same_pattern(&self, _id: Id, _role: Role) -> bool {
        #[cfg(feature = "slider")]
        {
            self.range(_id).is_some() == (_role == Role::Slider)
        }
        #[cfg(not(feature = "slider"))]
        {
            true
        }
    }

    #[cfg(feature = "slider")]
    pub(super) fn range(&self, id: Id) -> Option<display::host::SliderValue> {
        self.ranges
            .iter()
            .find(|(key, _)| *key == id)
            .map(|(_, value)| *value)
    }
}

#[derive(Default)]
struct Shown {
    version: u64,
    focus: Option<u32>,
    #[cfg(windows)]
    window: usize,
    items: Items,
    #[cfg(feature = "slider")]
    buttons: std::sync::OnceLock<Arc<[Button]>>,
    #[cfg(feature = "slider")]
    pressed: bool,
    #[cfg(feature = "slider")]
    pending: Weak<()>,
}

#[derive(Default)]
struct Readers {
    shown: Mutex<Weak<Mutex<Shown>>>,
    #[cfg(all(windows, feature = "player"))]
    media: win32::playback::Admission,
}

#[derive(Clone, Default)]
pub(super) struct Slot(Arc<std::sync::OnceLock<Readers>>);

#[cfg(all(windows, feature = "player"))]
impl Slot {
    pub(super) fn media(&self) -> Option<&win32::playback::Admission> {
        self.0.get().map(|r| &r.media)
    }
}

/// Whether this window lets another process or a global shortcut reach its commands.
pub(super) const fn exposed<C: Sources>() -> bool {
    #[cfg(feature = "fields")]
    if C::INPUTS > 1 {
        return false;
    }
    C::COMMAND_BUTTONS
}

/// Refuse a shortcut that could never run a command before the window reserves it.
#[cfg(feature = "global-shortcuts")]
pub(super) fn check_shortcut<C: Sources>(
    plan: &exact_plan::Plan,
    manifest: Option<&str>,
) -> Result<(), String> {
    use exact_core_plan::{
        binds_focus_or_link, button, closed_words, enclosing_row, handles, node_bindings,
        vocab::PropId::{AccessibilityKeyShortcuts, AccessibilityRole},
        BindingKey,
    };
    use std::iter::successors;
    let Some(key) = C::GLOBAL_SHORTCUT else {
        return Ok(());
    };
    if !matches!(key, "PrintScreen" | "Control+Shift+PrintScreen") {
        return Err("Set GLOBAL_SHORTCUT to PrintScreen or Control+Shift+PrintScreen".into());
    }
    let manifest = serde_json::from_str(manifest.unwrap_or("{}"));
    let manifest = manifest.map_err(|e| format!("app.json: {e}"))?;
    require_grant(&manifest, "device.global-shortcuts")?;
    if !exposed::<C>() {
        return Err("GLOBAL_SHORTCUT requires COMMAND_BUTTONS and at most one input".into());
    }
    // Follow what `publish_buttons` lists. A component's own body can mount
    // elsewhere, so look no further than its root.
    let runs = |node: &exact_plan::NodesRow| {
        let native = node.node_type == NodeType::Pressable as u8 || button(plan, node);
        let command = match node_bindings(plan, node).find(|b| b.is_prop(AccessibilityRole)) {
            Some(role) => {
                let mut named = false;
                let button = |s: &str| {
                    let mut words = s.split_ascii_whitespace();
                    named |= words.any(|word| word.eq_ignore_ascii_case("button"));
                };
                let possible = !closed_words(plan, &role, button) || named;
                possible && (native || binds_focus_or_link(plan, node))
            }
            None => native,
        };
        let scrolls = |n: exact_plan::NodesRow| {
            NodeType::from_wire(n.node_type).is_some_and(NodeType::scrolls_by_default)
        };
        command
            && handles(plan, node, exact_plan::EventKind::Press)
            && (C::SCROLL_BUTTONS
                || !successors(Some(*node), |n| {
                    enclosing_row(plan, n).map(|p| plan.node(p))
                })
                .any(scrolls))
    };
    let mut named = false;
    let known = plan.nodes.iter().filter(runs).all(|node| {
        node_bindings(plan, &node).all(|b| {
            let word = |s: &str| named |= names(s, key);
            !b.is_prop(AccessibilityKeyShortcuts) || closed_words(plan, &b, word)
        })
    });
    if known && !named {
        return Err(format!("Name {key} in one button's aria-keyshortcuts"));
    }
    Ok(())
}

#[cfg(feature = "global-shortcuts")]
pub(super) fn names(shortcuts: &str, key: &str) -> bool {
    shortcuts.split_ascii_whitespace().any(|k| k == key)
}

#[derive(Clone)]
pub struct Watch {
    pub(super) targets: Targets,
    shown: Arc<Mutex<Shown>>,
}

impl Targets {
    /// Request the commands at the next presentation. Send Expose for an idle window.
    pub fn watch_buttons(&self) -> Watch {
        let mut slot = self
            .buttons
            .0
            .get_or_init(Default::default)
            .shown
            .lock()
            .unwrap();
        let shown = slot.upgrade().unwrap_or_default();
        *slot = Arc::downgrade(&shown);
        Watch {
            targets: self.clone(),
            shown,
        }
    }
}

impl Watch {
    #[cfg(windows)]
    pub(super) fn notify(&self, window: usize) {
        self.shown.lock().unwrap().window = window;
    }

    #[cfg(windows)]
    pub(super) fn items(&self) -> Items {
        self.shown.lock().unwrap().items.clone()
    }

    /// Whether a displayed control is at this window pixel. A window with DirectWrite maps a
    /// click to the same pixels at any scale.
    #[cfg(all(windows, feature = "titlebar", not(feature = "warp")))]
    pub(super) fn covers(&self, x: i32, y: i32) -> bool {
        let shown = self.shown.lock().unwrap();
        shown.items.controls.iter().any(|b| b.bounds.contains(x, y))
    }

    pub fn current(&self) -> Arc<[Button]> {
        let shown = self.shown.lock().unwrap();
        let items = &shown.items;
        #[cfg(feature = "slider")]
        if !items.ranges.is_empty() {
            return shown
                .buttons
                .get_or_init(|| {
                    items
                        .controls
                        .iter()
                        .filter(|b| items.range(b.id).is_none())
                        .cloned()
                        .collect()
                })
                .clone();
        }
        items.controls.clone()
    }

    /// Visible sliders in paint order, including disabled controls.
    #[cfg(feature = "slider")]
    pub fn sliders(&self) -> Vec<Slider> {
        let items = self.shown.lock().unwrap().items.clone();
        items
            .controls
            .iter()
            .filter_map(|b| {
                let range = items.range(b.id)?;
                Some(Slider {
                    id: b.id,
                    name: b.name.clone(),
                    bounds: b.bounds,
                    enabled: b.enabled,
                    focused: b.focused,
                    range,
                })
            })
            .collect()
    }

    /// Reserve a single queued adjustment until delivery or cancellation.
    #[cfg(feature = "slider")]
    pub fn set_value(&self, id: Id, value: f64) -> Option<Message> {
        self.request(id, Action::Adjust(value, Arc::new(()))).ok()
    }

    pub fn invoke(&self, id: Id) -> Option<Message> {
        self.request(id, Action::Invoke).ok()
    }

    pub fn focus(&self, id: Id) -> Option<Message> {
        self.request(id, Action::Focus).ok()
    }

    /// Run the one presented button that names `key`.
    #[cfg(feature = "global-shortcuts")]
    pub fn shortcut(&self, key: &str) -> Option<Message> {
        let only = |items: &Items| {
            let named = items.controls.iter().filter(|b| names(&b.shortcuts, key));
            #[cfg(feature = "slider")]
            let named = named.filter(|b| items.range(b.id).is_none());
            let mut named = named.map(|b| b.id);
            named.next().filter(|_| named.next().is_none())
        };
        self.submit(only, Action::Invoke).ok()
    }

    pub(super) fn request(&self, id: Id, action: Action) -> Result<Message, Denied> {
        self.submit(|_| Some(id), action)
    }

    /// Choose the button in the same presentation the message carries.
    fn submit(
        &self,
        choose: impl FnOnce(&Items) -> Option<Id>,
        action: Action,
    ) -> Result<Message, Denied> {
        let shown = self.shown.lock().unwrap();
        let mut message = self.targets.capture(Input::Tick);
        if message.version != shown.version {
            return Err(Denied::Retired);
        }
        let id = choose(&shown.items).ok_or(Denied::Retired)?;
        let mut items = shown.items.controls.iter();
        let item = items.find(|b| b.id == id).ok_or(Denied::Retired)?;
        if !item.enabled {
            return Err(Denied::Disabled);
        }
        #[cfg(feature = "slider")]
        match &action {
            Action::Invoke if shown.items.range(id).is_some() => return Err(Denied::Retired),
            Action::Adjust(value, token) => {
                let range = shown.items.range(id).ok_or(Denied::Retired)?;
                if !range.accepts(*value) {
                    return Err(Denied::Invalid);
                }
                if shown.pressed || shown.pending.upgrade().is_some() {
                    return Err(Denied::Busy);
                }
                let mut shown = shown;
                shown.pending = Arc::downgrade(token);
            }
            _ => {}
        }
        message.button = Some(Request { id, action });
        Ok(message)
    }
}

pub(super) enum Denied {
    Retired,
    Disabled,
    #[cfg(feature = "slider")]
    Invalid,
    #[cfg(feature = "slider")]
    Busy,
}

pub(super) enum Action {
    Invoke,
    Focus,
    #[cfg(feature = "slider")]
    Adjust(f64, Arc<()>),
}

pub(super) struct Request {
    id: Id,
    action: Action,
}

impl Request {
    #[cfg(any(feature = "picker-result", all(windows, feature = "copy-text")))]
    pub(super) fn invokes(&self) -> bool {
        matches!(self.action, Action::Invoke)
    }

    pub(super) fn deliver<C: Sources>(self, host: &mut Host<C>) -> Result<(), String> {
        let node = self.id.node;
        if !host.stale()
            && host.snapshot().header.session == self.id.session
            && host.live_generation(node) == Some(self.id.generation)
        {
            match self.action {
                Action::Invoke => host.press(node)?,
                #[cfg(feature = "slider")]
                Action::Focus if host.snapshot().role(node) == Some(Role::Slider) => {
                    host.focus_slider(node)
                }
                Action::Focus => host.set_focus(Some(node)),
                #[cfg(feature = "slider")]
                Action::Adjust(value, _) => {
                    host.set_slider_value(node, value)?;
                }
            }
        }
        Ok(())
    }
}

fn eligible<C: Sources>(scene: &exact_scene::Snapshot, node: u32) -> bool {
    let mut at = Some(node);
    while let Some(id) = at {
        if scene
            .row::<Authored>(id)
            .is_some_and(|(r, _)| r.state & state::HIDDEN != 0)
            || scene
                .item(id)
                .is_none_or(|row| !C::SCROLL_BUTTONS && row.node.flags & flag::SCROLLS != 0)
        {
            return false;
        }
        at = scene.parent(id);
    }
    true
}

impl Viewport {
    pub(super) fn publish_buttons<C: Sources>(&self, host: &Host<C>, controls: &[Control]) {
        if !exposed::<C>() || self.shown.0 == 0 || self.shown.1 == 0 {
            return;
        }
        let Some(slot) = self
            .targets
            .buttons
            .0
            .get()
            .and_then(|slot| slot.shown.lock().unwrap().upgrade())
        else {
            return;
        };
        let version = self.targets.version.load(Ordering::Acquire);
        let shown = slot.lock().unwrap();
        #[cfg(feature = "slider")]
        let shown = {
            let mut shown = shown;
            shown.pressed = C::RANGE_CONTROLS && host.view().slider.is_some();
            shown
        };
        if shown.version == version && shown.focus == host.focus() {
            return;
        }
        let previous = shown.items.clone();
        drop(shown);
        let scene = host.snapshot();
        let grid = Grid::new(host.size(), self.shown);
        let mounted: HashMap<_, _> = previous
            .controls
            .iter()
            .map(|b| (b.id.node, b.id))
            .collect();
        #[cfg(feature = "slider")]
        let mut ranges = Vec::new();
        let controls: Arc<[Button]> = controls
            .iter()
            .filter_map(|control| {
                let node = control.node;
                let bounds = grid.rect(control.rect.intersect(control.clip));
                if bounds.is_empty() {
                    return None;
                }
                let role = scene.role(node)?;
                let meta = host.companion().nodes.get(&node);
                match role {
                    Role::Button if meta.is_some_and(|m| m.has_press) => {}
                    #[cfg(feature = "slider")]
                    Role::Slider if C::RANGE_CONTROLS => {}
                    _ => return None,
                }
                if !eligible::<C>(scene, node) {
                    return None;
                }
                let item = scene.item(node)?.node;
                let session = scene.header.session;
                let generation = item.generation;
                let id = mounted
                    .get(&node)
                    .copied()
                    .filter(|b| b.session == session && b.generation == generation)
                    .filter(|id| previous.same_pattern(*id, role))
                    .unwrap_or(Id {
                        session,
                        node,
                        generation,
                        appeared: version,
                    });
                let name = scene.name(node).filter(|name| !name.is_empty())?;
                #[cfg(feature = "slider")]
                if role == Role::Slider {
                    ranges.push((id, host.slider_value(node)?));
                }
                Some(Button {
                    id,
                    name,
                    shortcuts: meta
                        .and_then(|m| m.aria_keyshortcuts.clone())
                        .unwrap_or_default(),
                    bounds,
                    enabled: item.flags & flag::DISABLED == 0,
                    focused: host.focus() == Some(node),
                })
            })
            .collect();
        let mut shown = slot.lock().unwrap();
        shown.version = version;
        shown.focus = host.focus();
        let items = Items {
            controls,
            #[cfg(feature = "slider")]
            ranges: ranges.into(),
        };
        if shown.items != items {
            shown.items = items;
            #[cfg(feature = "slider")]
            shown.buttons.take();
            #[cfg(windows)]
            if shown.window != 0 {
                let window = shown.window;
                drop(shown);
                win32::access::changed(window);
            }
        }
    }
}
