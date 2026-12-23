//! The worker is the sole owner of the app. An input names the visit the user saw.
use super::*;
use crate::{paint, Host, Rect};
use backend::{Backend, Surface};
use exact_engine_api::Engine;
use exact_scene::{flag, state, Authored, Role, Text};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

mod input;
mod project;
use input::Visits;
pub(super) use input::{watch_parent, Action, Interactions, Jump, Port, Receipt, Target};
#[cfg(test)]
use project::reserve_list;
use project::{project, Pictures};

#[cfg(feature = "providers")]
impl Control {
    pub fn child_data(&self) -> Result<(&str, &str), String> {
        self.child
            .as_deref()
            .and_then(|data| data.split_once('\0'))
            .ok_or_else(|| "invalid Linux view payload".into())
    }
}

pub(super) struct Control {
    pub palette: paint::Palette,
    #[cfg(feature = "providers")]
    child: Option<String>,
    #[cfg(feature = "commands")]
    pub picker: Option<std::sync::Arc<exact_core_engine::forms::Picker>>,
    #[cfg(feature = "commands")]
    pub form: Option<Box<exact_core_engine::forms::FormState>>,
    #[cfg(feature = "commands")]
    pub choices: Option<std::sync::Arc<exact_core_engine::forms::Choices>>,
    #[cfg(feature = "transfers")]
    pub transfer: Option<Box<drag::Site>>,
    #[cfg(feature = "reader-trial")]
    pub document: Option<Box<reader::Packet>>,
    #[cfg(feature = "showcase")]
    pub region: Option<Box<regions::Packet>>,
    pub port: Option<Port>,
    pub sticky: Option<scroll::Sticky>,
    pub material: Option<u32>,
    pub background: Option<exact_scene::Paint>,
    /// Only for a presenter that composes every box.
    #[cfg_attr(not(feature = "wayland-desktop"), allow(dead_code))]
    pub inner: Option<Box<Inner>>,
    /// The width its text was measured with, before it moved to whole pixels.
    #[cfg_attr(not(feature = "wayland-desktop"), allow(dead_code))]
    pub span: f32,
    pub target: Target,
    pub kind: Kind,
    pub rect: Rect,
    pub enabled: bool,
    pub title: String,
    pub runs: Vec<text::Run>,
    pub name: String,
    pub meta: exact_core_engine::TerminalNodeMeta,
    pub menu: Option<Box<layers::Command>>,
    #[cfg(all(feature = "commands", feature = "origin"))]
    pub link: Option<std::sync::Arc<origin::links::Link>>,
    pub handle: Option<Box<height::Handle>>,
    pub role: Role,
    pub state: u32,
    pub value: u32,
    pub symbol: Option<&'static str>,
    pub graphic: Option<vector::Graphic>,
    pub photo: Option<raster::Photo>,
    pub multiline: bool,
    pub hidden: bool,
    pub parent: Option<Target>,
    pub group: bool,
    pub passive: bool,
    pub modal: bool,
    pub font: Option<f32>,
    pub ink: Option<u32>,
    pub style: Option<exact_scene::TextStyle>,
}

/// Where a box shows its content, as whole-pixel or authored insets from its
/// top, right, bottom and left edges.
#[derive(Clone, PartialEq)]
pub(super) struct Inner {
    /// Set when the box clips what it contains.
    pub clip: Option<[i32; 4]>,
    /// The padding and border around the box's own text.
    pub text: [f32; 4],
}

pub(super) struct Modal {
    pub material: Option<u32>,
    pub radius: f32,
    pub title: String,
    pub rect: Rect,
    pub alert: bool,
}

pub(super) enum Background {
    Pixels(Vec<u8>),
    Fills(std::sync::Arc<[paint::Quad]>),
}

#[derive(Default)]
pub(super) struct Frame {
    #[cfg(feature = "origin")]
    pub refusal: Option<Box<origin::startup::Prompt>>,
    #[cfg(feature = "signed-live")]
    pub step: Step,
    #[cfg(all(feature = "canvas-trial", exact_canvas_draw))]
    pub reload: bool,
    pub expedite: bool,
    #[cfg(feature = "providers")]
    pub view_commands: Vec<crate::providers::ViewCommand>,
    #[cfg(feature = "account")]
    pub screen: account::Screen,
    #[cfg(feature = "commands")]
    pub commands: commands::Bindings,
    #[cfg(feature = "commands")]
    pub epoch: u64,
    pub title: Option<String>,
    pub url: String,
    pub live: Vec<(Target, bool, String)>,
    // None retains the presented ground. One native-endian RGB24 word fills the viewport.
    pub background: Option<Background>,
    pub size: (u32, u32),
    #[cfg(all(feature = "canvas-trial", exact_canvas_draw))]
    pub projections: Vec<canvas::Layer>,
    pub controls: Vec<Control>,
    pub layers: layers::Stack,
    pub dialog: Option<Modal>,
    pub back: Option<u64>,
    #[cfg_attr(not(feature = "wayland-desktop"), allow(dead_code))]
    pub palette: paint::Palette,
    pub edit: u64,
    pub receipt: Receipt,
    pub parts: HashMap<u32, exact_core_engine::ReorderPart>,
    pub blur: Option<crate::host::Editor>,
    pub aim: Vec<(u32, crate::host::Aimed)>,
}

mod live;
use live::{limit_fills, next_ground, LiveRegions, ShownGround, MAX_MOVING};

pub(super) const PIXEL_LIMIT: i32 = 16_777_216;

pub(super) fn dimensions(w: i32, h: i32) -> Result<(u32, u32), String> {
    match w.checked_mul(h) {
        Some(1..=PIXEL_LIMIT) if w > 0 => Ok((w as u32, h as u32)),
        _ => Err("Linux window exceeds the 16 megapixel limit".into()),
    }
}

#[cfg(test)]
#[path = "../../tests/desktop/projection.rs"]
mod tests;

pub(super) struct Channels {
    pub open_web: Box<dyn Fn(String) + Send>,
    pub opening: Option<exact_core_plan::lists::program::Handoff>,
    pub scale: i32,
    /// The presenter draws every box, so the ground stays one colour.
    pub whole: bool,
    pub drain_on_close: bool,
    pub system: appearance::System,
    pub entry: LaunchUrl,
    #[cfg(feature = "commands")]
    pub commands: bool,
    #[cfg(feature = "commands")]
    pub port: Option<windows::Port>,
    pub input: Sender<Action>,
    pub events: Receiver<Action>,
    pub frames: UnboundedSender<Result<Frame, String>>,
}

mod start;
pub(super) use start::work;
#[cfg(feature = "facts")]
pub(super) use start::work_session;

#[cfg(feature = "signed-live")]
use updates::live::{Control as DeliveryControl, Event as Update, Step};

pub(super) fn drive<const MOTION: bool, B: Backend>(
    mut host: B,
    mut interactions: Interactions,
    catalogue: vector::Catalogue,
    images: impl Into<raster::Opening>,
    symbol_size: f32,
    origin: Instant,
    Channels {
        open_web,
        opening,
        scale: _,
        whole,
        drain_on_close,
        entry: _,
        mut system,
        input,
        events,
        frames,
        #[cfg(feature = "commands")]
        commands,
        #[cfg(feature = "commands")]
        mut port,
    }: Channels,
    #[cfg(feature = "signed-live")] mut update: Option<&mut DeliveryControl<'_, B>>,
) -> Result<(), String> {
    #[cfg(feature = "commands")]
    let ticket = windows::Ticket::for_port(port.as_ref());
    let mut live = LiveRegions::default();
    let images = images.into();
    let symbols = vector::symbols(&images.inputs)?;
    let mut cache = raster::Cache::new(images, input);
    let clock = move || origin.elapsed().as_secs_f64() * 1000.;
    let mut serial = 0;
    let mut visits = Visits::default();
    visits.rows = exact_core_plan::lists::program::Visit::new(opening);
    let mut session = |host: &mut B,
                       serial: &mut u64,
                       #[cfg(feature = "signed-live")] update: &mut Option<
        &mut DeliveryControl<'_, B>,
    >|
     -> Result<(), String> {
        let mut receipt = Receipt {
            id: *serial,
            ..Default::default()
        };
        #[cfg(feature = "transfers")]
        let mut transfers = drag::Session::default();
        #[cfg(feature = "commands")]
        let mut pickers = input::Pickers::default();
        #[cfg(feature = "commands")]
        cache.revoke();
        let mut pending = None;
        let mut shown: ShownGround = None;
        let mut displayed = paint::Palette::default();
        let mut last_positions = None;
        let mut resume_input = false;
        let mut queued = std::collections::VecDeque::new();
        let mut hold = None;
        let mut edit = 0;
        let mut previous = None;
        let mut activated = false;
        let mut changed = false;
        #[cfg(feature = "commands")]
        let mut epoch = ticket.epoch();
        let mut draining = false;
        let mut flushing = false;
        #[cfg(feature = "account")]
        let mut screen = account::Screen::Fixed;
        loop {
            #[cfg(all(feature = "canvas-trial", exact_canvas_draw))]
            if host.take_reload() {
                let _ = frames.unbounded_send(Ok(Frame {
                    reload: true,
                    ..Default::default()
                }));
                break;
            }
            // A press with no revision must not advance a later background update.
            let activation = std::mem::take(&mut activated);
            #[cfg(feature = "commands")]
            let Some(turn) = ticket.enter()?
            else {
                return Ok(());
            };
            #[cfg(feature = "commands")]
            if let Some(port) = &mut port {
                if epoch != ticket.epoch() {
                    epoch = ticket.epoch();
                    queued.clear();
                    pending = None;
                    shown = None;
                    previous = None;
                    hold = None;
                    edit = 0;
                    changed = true;
                    resume_input = false;
                    live = LiveRegions::default();
                    cache.revoke();
                    pickers = input::Pickers::default();
                    host.revoke()?;
                }
                host.report(port);
            }
            #[cfg(feature = "account")]
            {
                let current = host.screen();
                if screen.expired() {
                    // A retired screen may never paint. Its receipts and input cannot
                    // advance another engine, even if the scene starts at the same ids.
                    pending = None;
                    shown = None;
                    displayed = paint::Palette::default();
                    #[cfg(feature = "commands")]
                    {
                        cache.revoke();
                        pickers = input::Pickers::default();
                    }
                    queued.clear();
                    resume_input = false;
                    previous = None;
                    hold = None;
                    live = LiveRegions::default();
                    let blank = Frame {
                        size: (1, 1),
                        screen: account::Screen::Waiting,
                        ..Default::default()
                    };
                    if frames.unbounded_send(Ok(blank)).is_err() {
                        return Ok(());
                    }
                }
                screen = current;
                if matches!(screen, account::Screen::Waiting) {
                    if draining {
                        break;
                    }
                    match account::wait(&events, &frames, host, clock()) {
                        Action::End => break,
                        Action::Appearance(current) => system = current,
                        Action::Image(url, serial, image) => cache.finish(url, serial, image),
                        action @ (Action::Size(..) | Action::Retry(_)) => host.input(action)?,
                        _ => host.settle()?,
                    }
                    continue;
                }
            }
            if MOTION && pending.is_none() && queued.is_empty() {
                host.advance_height(clock())?;
            }
            // A busy clock can dirty every frame before its receipt arrives.
            // Give a waiting input one turn before staging the next frame.
            let can_stage = pending.is_none() && !std::mem::take(&mut resume_input);
            #[cfg(feature = "signed-live")]
            let step = if can_stage && queued.is_empty() {
                match update.as_mut() {
                    Some(control) => control(host, Update::Idle)?,
                    None => Step::None,
                }
            } else {
                Step::None
            };
            #[cfg(feature = "signed-live")]
            if step != Step::None {
                changed = true;
                if step == Step::Replace {
                    shown = None;
                    previous = None;
                    live = LiveRegions::default();
                    hold = None;
                    last_positions = None;
                    edit = 0;
                }
            }
            let palette = appearance::resolve(host.surface().engine.app_scheme(), system);
            let ground = if can_stage {
                changed |= palette != displayed;
                host.appearance(palette.dark, palette.system_accent)?;
                host.picture(clock())?
            } else {
                None
            };
            #[cfg(feature = "commands")]
            {
                drop(turn);
                if ticket.retired() {
                    return Ok(());
                }
                if ticket.epoch() != epoch {
                    continue;
                }
            }
            let surface = host.surface();
            let scope = (
                surface.nav.visit,
                surface.nav.panels.clone(),
                surface.view.companion.open_modals.last().cloned(),
                #[cfg(all(feature = "commands", feature = "origin"))]
                surface.collection_modal,
            );
            if previous.as_ref() != Some(&scope) {
                let new_page = previous
                    .as_ref()
                    .is_none_or(|old| old.0 != scope.0 || old.1 != scope.1);
                #[cfg(feature = "transfers")]
                if transfers.leaves(scope.0, scope.2.is_some()) {
                    host.transfer(&mut transfers, drag::Event::Revoke)?;
                    changed = true;
                    continue;
                }
                visits.change(new_page, scope.2.is_some());
                previous = Some(scope);
            }
            let active = visits.active;
            // A turn can move passive leaves without publishing a new scene.
            let positions = surface.engine.presentation_offsets().map(|(id, _)| id);
            // A reply can change a handler while its old scene waits for paint.
            // Even a reply with identical pixels ends the contact.
            if MOTION && receipt.deliveries != host.deliveries() {
                changed = true;
                hold = None;
            }
            #[cfg(feature = "transfers")]
            if can_stage && !changed && ground.is_none() && !host.stale() {
                changed = transfers.lifts_changed(surface.engine);
            }
            if can_stage
                && (ground.is_some() || host.stale() || changed || positions != last_positions)
            {
                last_positions = positions;
                changed = false;
                let scene = surface.view.snapshot;
                let (rows, vectors) = surface
                    .media
                    .map(|(r, v)| (r.as_slice(), v.as_slice()))
                    .unwrap_or_default();
                let (photos, sizes) = {
                    #[cfg(feature = "commands")]
                    let _images = if rows.is_empty() {
                        None
                    } else {
                        let Some(turn) = ticket.enter()? else {
                            return Ok(());
                        };
                        Some(turn)
                    };
                    cache.resolve(host.provider(), scene, rows, symbol_size)
                };
                #[cfg(feature = "canvas-trial")]
                let photos = {
                    let mut photos = photos;
                    host.canvases(&mut photos);
                    photos
                };
                let mut drawings = vector::resolve(scene, &catalogue, vectors)?;
                for row in rows.iter().filter(|row| row.kind == 2) {
                    let Some(record) = surface
                        .view
                        .companion
                        .nodes
                        .get(&row.node)
                        .and_then(|m| m.image_source.as_ref())
                        .and_then(|source| symbols.get(source))
                    else {
                        continue;
                    };
                    if let Some(item) = scene.item(row.node) {
                        let size = (
                            item.node.width.round() as i32,
                            item.node.height.round() as i32,
                        );
                        drawings.insert(row.node, vector::Graphic::symbol(record, row.tint, size));
                    }
                }
                let outcomes = cache.outcomes(scene, rows, &drawings);
                let mut parts = HashMap::new();
                if MOTION && interactions.reorder {
                    use exact_core_engine::ReorderPart::*;
                    for part in surface.engine.terminal_reorders() {
                        let (List { node, .. } | Row { node, .. } | Handle { node, .. }) = part;
                        parts.insert(node, part);
                    }
                }
                let mut fills = Vec::new();
                let (staged, controls, dialog) = project::<MOTION>(
                    &mut fills,
                    &surface,
                    ground,
                    &visits,
                    interactions.routed,
                    &parts,
                    Pictures {
                        palette,
                        whole,
                        #[cfg(feature = "commands")]
                        panes: port
                            .as_ref()
                            .and_then(|p| p.workspace.as_ref())
                            .map_or(&[], |w| w.layout.panes.as_slice()),
                        #[cfg(feature = "showcase")]
                        registry: host.provider().regions(),
                        #[cfg(feature = "reader-trial")]
                        documents: host.provider().documents(),
                        drawings,
                        photos,
                        images: rows,
                    },
                    #[cfg(feature = "world-trial")]
                    &mut receipt,
                )?;
                #[cfg(feature = "commands")]
                let controls = pickers.stage(controls, active);
                #[cfg(feature = "transfers")]
                transfers.remember_lifts(&controls);
                if MOTION {
                    receipt.deliveries = host.deliveries();
                }
                receipt.id += 1;
                *serial = receipt.id;
                receipt.hold = hold.take();
                let (background, next) = next_ground(&shown, &staged.frame, &surface, fills);
                let frame = Frame {
                    #[cfg(feature = "origin")]
                    refusal: None,
                    #[cfg(feature = "signed-live")]
                    step,
                    #[cfg(all(feature = "canvas-trial", exact_canvas_draw))]
                    reload: false,
                    expedite: receipt.id == 1 || activation,
                    #[cfg(feature = "commands")]
                    epoch,
                    #[cfg(feature = "account")]
                    screen: screen.clone(),
                    #[cfg(feature = "commands")]
                    commands: if commands {
                        commands::Bindings::read(&surface, active)
                    } else {
                        Default::default()
                    },
                    parts,
                    url: surface.engine.url(),
                    title: surface.title(),
                    live: live.changes(&controls),
                    layers: layers::Stack::read(&surface, active),
                    background,
                    size: surface.view.size,
                    #[cfg(all(feature = "canvas-trial", exact_canvas_draw))]
                    projections: host.projections(&controls)?,
                    controls,
                    back: (dialog.is_some() || surface.nav.back).then_some(active),
                    dialog,
                    palette,
                    edit,
                    receipt,
                    blur: host.blur(),
                    aim: host.aim(),
                    #[cfg(feature = "providers")]
                    view_commands: host.view_commands(),
                };
                if frames.unbounded_send(Ok(frame)).is_err() {
                    return Ok(());
                }
                host.hold();
                pending = Some((staged, sizes, outcomes, palette, next));
            }
            let ready = if draining || flushing || pending.is_none() {
                queued.pop_front()
            } else {
                None
            };
            if ready.is_none() {
                flushing = false;
            }
            let action = if let Some(action) = ready.or_else(|| interactions.first.take()) {
                action
            } else if draining {
                break;
            } else if let Some(deadline) = host.deadline() {
                match events.recv_timeout(Duration::from_secs_f64(
                    ((deadline - clock()) / 1000.).max(0.),
                )) {
                    Ok(a) => a,
                    Err(RecvTimeoutError::Timeout) => {
                        #[cfg(feature = "commands")]
                        let Some(_turn) = ticket.enter()?
                        else {
                            return Ok(());
                        };
                        host.wake(clock())?;
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            } else {
                events.recv().unwrap_or(Action::End)
            };
            #[cfg(feature = "commands")]
            let Some(_turn) = ticket.enter()?
            else {
                return Ok(());
            };
            // The worker must not wait on the frame clock. Hold only inputs that
            // might refer to the incoming frame until the display confirms it.
            match action {
                #[cfg(feature = "signed-live")]
                Action::Live(event) => {
                    let Some(control) = update.as_mut() else {
                        continue;
                    };
                    match event {
                        Update::Failed(id) if id == receipt.id && pending.is_some() => {
                            control(host, event)?;
                            pending = None;
                            shown = None;
                            queued.clear();
                        }
                        Update::Painted(_, id, _) if id == receipt.id && pending.is_some() => {
                            control(host, event)?;
                        }
                        #[cfg(feature = "signed-network")]
                        Update::Download(_) => {
                            control(host, event)?;
                        }
                        Update::Stable(..) => {
                            control(host, event)?;
                        }
                        _ => {}
                    }
                    continue;
                }
                // No more frames are guaranteed. Finish earlier user actions in order,
                // still checking each against the displayed and mounted controls.
                Action::End if drain_on_close && !queued.is_empty() => {
                    draining = true;
                    continue;
                }
                #[cfg(feature = "activities")]
                Action::Activity(_) => {
                    host.input(action)?;
                    continue;
                }
                Action::End => {
                    #[cfg(feature = "transfers")]
                    if transfers.active() {
                        host.transfer(&mut transfers, drag::Event::Close)?;
                    }
                    break;
                }
                #[cfg(feature = "commands")]
                Action::Open(issuing, _) if issuing != epoch => continue,
                #[cfg(feature = "commands")]
                Action::Active(_) | Action::Open(..) => {
                    host.input(action)?;
                    continue;
                }
                Action::Wake => {
                    host.settle()?;
                    #[cfg(feature = "reader-trial")]
                    {
                        changed |= host.provider().documents().is_some();
                    }
                    #[cfg(feature = "transfers")]
                    {
                        changed |= transfers.active();
                    }
                    // A resource handle can change without a layout or text change.
                    #[cfg(feature = "showcase")]
                    {
                        changed |= host.provider().regions().is_some();
                    }
                    continue;
                }
                Action::Appearance(current) => {
                    system = current;
                    continue;
                }
                Action::Presented(id) => {
                    if id == receipt.id {
                        if let Some((staged, sizes, outcomes, palette, next)) = pending.take() {
                            host.present(staged, &sizes)?;
                            displayed = palette;
                            if next.is_some() {
                                shown = next;
                            }
                            resume_input = !queued.is_empty();
                            if !outcomes.is_empty() {
                                host.image_results(outcomes)?;
                            }
                        }
                    }
                    continue;
                }
                Action::Image(url, serial, image) => {
                    cache.finish(url, serial, image);
                    changed = true;
                    continue;
                }
                _ if pending.is_some() && !draining && !flushing => {
                    // Focus loss and hide can suspend painting indefinitely.
                    // Process the earlier actions against the last displayed view.
                    #[cfg(feature = "world-trial")]
                    if matches!(&action, Action::Canvas(event) if event.boundary()) {
                        flushing = true;
                    }
                    // A burst of motion before the next paint has one final offset.
                    // Preserve ordering across distinct ports, edits and activations.
                    match (queued.back_mut(), &action) {
                        (Some(Action::Scroll(a, value)), Action::Scroll(b, next)) if a == b => {
                            *value = *next;
                        }
                        (Some(Action::Height(a, prev)), Action::Height(b, next))
                            if a == b && prev.follows(next) =>
                        {
                            prev.input = next.input;
                        }
                        #[cfg(all(feature = "canvas-trial", exact_canvas_draw))]
                        (Some(Action::CanvasSize(old)), Action::CanvasSize(next)) => *old = *next,
                        (Some(Action::Size(w, h)), Action::Size(x, y)) => {
                            (*w, *h) = (*x, *y);
                        }
                        _ => queued.push_back(action),
                    }
                    continue;
                }
                _ => {}
            }
            let surface = host.surface();
            let action = visits.validate(surface.engine, action);
            #[cfg(feature = "commands")]
            if let Action::Command(target, key) = &action {
                if commands
                    && commands::Bindings::read(&surface, active).owns(*target, key.as_ref())
                {
                    host.input(Action::Press(*target))?;
                    activated = true;
                }
                continue;
            }
            #[cfg(feature = "reader-trial")]
            if let Action::Approve(grant, answer) = action {
                let _ = answer.send(grant.current(&surface, active));
                continue;
            }
            let live = |t: Target| {
                surface.view.snapshot.item(t.node).is_some_and(|i| {
                    t.visit == active && i.node.generation == t.generation && !surface.inert(t.node)
                })
            };
            #[cfg(feature = "transfers")]
            if let Action::Transfer(event) = action {
                if event.current(receipt.id, live) {
                    changed |= !matches!(*event, drag::Event::Preview { .. });
                    host.transfer(&mut transfers, *event)?;
                }
                continue;
            }
            let shown = |t: Target| {
                let n = surface.view.snapshot.item(t.node)?.node;
                if !live(t)
                    || n.flags & flag::DISABLED != 0
                    || !surface.presented?.controls.iter().any(|c| c.node == t.node)
                {
                    return None;
                }
                Kind::of(n.kind)
            };
            #[cfg(feature = "commands")]
            if let Action::Files(job) = action {
                if shown(job.target) == Some(Kind::File)
                    && pickers.current(job.target, &job.field)
                    && surface.engine.picker(job.target.node).as_ref() == Some(&job.field)
                {
                    changed |= cache.import(*job, port.as_ref(), host)?;
                }
                continue;
            }
            match &action {
                #[cfg(feature = "world-trial")]
                Action::Canvas(event) if event.current(receipt.canvas) => {}
                #[cfg(feature = "reader-trial")]
                Action::Measured(value) if value.grant.current(&surface, active) => {}
                #[cfg(feature = "guest-trial")]
                Action::Message(value) if value.current(&surface, active) => {}
                #[cfg(feature = "providers")]
                Action::Child(t, message)
                    if message.active()
                        && live(*t)
                        && surface.view.snapshot.item(t.node).is_some_and(|i| {
                            i.node.flags & flag::DISABLED == 0
                                && Kind::of(i.node.kind) == Some(Kind::NativeView)
                        }) => {}
                #[cfg(all(feature = "canvas-trial", exact_canvas_draw))]
                Action::CanvasSize(_) => {}
                Action::Size(w, h) if dimensions(*w, *h)? != surface.view.size => {}
                Action::Jump(j) if j.key.is_some() && live(j.owner) => {}
                Action::Window(t, positions) if live(*t) => {
                    for position in *positions {
                        host.input(Action::Scroll(*t, position))?;
                    }
                    continue;
                }
                Action::Scroll(t, _) | Action::Hover(t, _) if live(*t) => {}
                Action::Height(t, _) if MOTION && live(*t) => {}
                Action::Gesture(t, frame, kind)
                    if MOTION
                        && live(*t)
                        && !changed
                        && !host.stale()
                        && receipt.accepts(*t, *frame) =>
                {
                    use exact_motion::gesture::GestureCommitKind::{LongPress, PanRelease};
                    if *frame != receipt.id && !matches!(kind, PanRelease { .. }) {
                        continue;
                    }
                    if *kind == LongPress {
                        hold = Some((*t, *frame));
                    }
                    changed = true;
                }
                Action::Dismiss(v, serial, depth)
                    if *v == active
                        && surface
                            .view
                            .menus
                            .is_some_and(|m| m.serial == *serial && *depth < m.stack.len()) => {}
                Action::Menu(t, binding)
                    if matches!(shown(*t), Some(Kind::Button | Kind::Pressable))
                        && layers::Command::read(&surface, t.node).as_ref() == Some(binding) => {}
                Action::Back(v) if active == *v => {}
                #[cfg(all(feature = "commands", feature = "origin"))]
                Action::Link(t, _)
                    if surface.collection_modal.is_some()
                        && matches!(shown(*t), Some(Kind::Button | Kind::Pressable)) =>
                {
                    host.input(action)?;
                    activated = true;
                    continue;
                }
                Action::Press(t) if matches!(shown(*t), Some(Kind::Button | Kind::Pressable)) => {
                    if input::intercept_press(&surface, *t, host, &open_web) {
                        continue;
                    }
                }
                #[cfg(feature = "commands")]
                Action::Control(t, edit)
                    if matches!(shown(*t), Some(Kind::Checkbox | Kind::Switch | Kind::Range)) =>
                {
                    // An intermediate range sample with no input handler has
                    // no revision. Restaging the old value would move the thumb.
                    use exact_core_engine::forms::ControlEdit::Adjust;
                    changed |= !matches!(edit, Adjust { commit: false, .. });
                }
                #[cfg(feature = "commands")]
                Action::Pick(t, picker, text) => {
                    changed = true;
                    if shown(*t) != Some(picker.kind)
                        || !pickers.take(*t, picker, text, surface.engine)
                    {
                        continue;
                    }
                }
                #[cfg(feature = "commands")]
                Action::Choose(t, frame, _) => {
                    changed = true;
                    if *frame != receipt.id || shown(*t) != Some(Kind::Select) {
                        continue;
                    }
                }
                #[cfg(all(feature = "canvas-trial", exact_canvas_draw))]
                Action::FieldKey(t, _) if shown(*t) == Some(Kind::Field) => {}
                Action::RefreshField(t) if live(*t) => {
                    changed = true;
                    continue;
                }
                Action::Editor(t, _, true) | Action::Submit(t, _)
                    if shown(*t) == Some(Kind::Field) => {}
                #[cfg(feature = "origin")]
                Action::Editor(t, n, false) if shown(*t) == Some(Kind::Field) => {
                    if let Some(value) = host.take_change(*t, *n) {
                        // A change can retire the field. Check the blur against its result.
                        host.input(Action::Change(*t, value))?;
                        queued.push_front(action);
                        continue;
                    }
                }
                Action::Editor(t, _, false) if live(*t) => {}
                Action::Edit(t, n, _) if t.visit == active || t.visit == visits.page => {
                    // A field may have become disabled or covered since GTK sent the edit.
                    edit = *n;
                    changed = true;
                    if shown(*t) != Some(Kind::Field) {
                        continue;
                    }
                }
                _ => continue,
            }
            #[cfg(feature = "reader-trial")]
            {
                changed |= host.provider().documents().is_some();
            }
            activated = action.activates();
            host.input(action)?;
        }
        host.close()
    };
    let result = loop {
        let result = session(
            &mut host,
            &mut serial,
            #[cfg(feature = "signed-live")]
            &mut update,
        );
        #[cfg(feature = "signed-live")]
        if result.is_err()
            && update
                .as_mut()
                .is_some_and(|control| control(&mut host, Update::Failed(serial)).is_ok())
        {
            continue;
        }
        break result;
    };
    let finish = host.finish(
        &events,
        #[cfg(feature = "commands")]
        &ticket,
    );
    result.and(finish)
}
