//! AppKit projections and queued input for the Apple engine owner (LLP 1252 §8).
use super::*;
#[cfg(all(exact_native, exact_host_appkit))]
use exact_apple_session::host_command_wire;
use exact_apple_session::host_viewport;
#[path = "worker_identifiers.rs"]
mod names;
pub use names::exact_worker_identifiers;
use names::IdentifierRows;

#[cfg(all(exact_host_appkit, exact_native))]
#[path = "worker_inspector.rs"]
mod inspector;

#[cfg(exact_host_appkit)]
#[path = "worker_list_placement.rs"]
mod list_placement;
#[cfg(exact_host_appkit)]
pub use list_placement::*;

// The caller transfers an unmeasured context with immutable font descriptors.
// Only the engine thread may create or access the lazy measurement caches.
struct MacFontSeed(ContextStyledMeasure);

// SAFETY: The entry point requires a unique transferable seed. Its drop callback
// also handles a rejected plan or a worker that never started.
unsafe impl Send for MacFontSeed {}

impl MacFontSeed {
    fn into_platform(self) -> Box<dyn StyledPlatform> {
        Box::new(self.0)
    }
}

/// # Safety
/// Supply readable plan bytes and transfer one retained, thread-safe font seed.
/// The callbacks must measure on the owner thread and release the seed exactly once.
#[no_mangle]
pub unsafe extern "C" fn exact_worker_create_mac_fonts(
    bytes: *const u8,
    len: usize,
    id: u64,
    width: f32,
    height: f32,
    font: f32,
    ctx: *mut c_void,
    drop_fn: WorkerCtxDrop,
    measure: WorkerStyledMeasure,
    links: *mut c_void,
) -> *mut c_void {
    let seed = MacFontSeed(ContextStyledMeasure {
        ctx,
        measure,
        drop_fn,
    });
    start_styled(
        bytes,
        len,
        id,
        host_viewport(width, height, font),
        links,
        move || seed.into_platform(),
    )
}

/// # Safety
/// The app is live for this call. Transfer either an unused retained font seed
/// or a worker-only context factory. Its callbacks must match the seed or factory.
#[cfg(all(exact_host_appkit, exact_core_product))]
#[no_mangle]
pub unsafe extern "C" fn exact_worker_create_mac_window(
    app: *mut c_void,
    id: u64,
    primary: bool,
    rooted: bool,
    width: f32,
    height: f32,
    font: f32,
    ctx: *mut c_void,
    create: Option<WorkerCtxCreate>,
    drop_fn: WorkerCtxDrop,
    measure: WorkerStyledMeasure,
) -> *mut c_void {
    let seed = MacFontSeed(ContextStyledMeasure {
        ctx,
        measure,
        drop_fn,
    });
    let_or_return!(Some(app) = exact_apple_session::retain_app(app) => ptr::null_mut());
    let session = WorkerSession::start(
        move |mailbox| {
            let platform = match create {
                Some(factory) => Box::new(ContextStyledMeasure {
                    ctx: factory(),
                    measure,
                    drop_fn,
                }) as Box<dyn StyledPlatform>,
                None => seed.into_platform(),
            };
            exact_apple_session::styled_window(
                app,
                id,
                primary,
                rooted,
                host_viewport(width, height, font),
                platform,
                move || mailbox.request_revision(),
            )
        },
        false,
        f64::from(height).max(200.0),
    );
    Box::into_raw(Box::new(session)).cast()
}

#[cfg(all(exact_host_appkit, exact_core_product))]
#[derive(Default)]
struct WindowIntents {
    pending: VecDeque<WindowIntent>,
    output: exact_apple_session::WindowIo,
}

#[cfg(all(exact_host_appkit, exact_core_product))]
impl WorkerCore {
    pub(super) fn publish_window_intents(&mut self) -> bool {
        let pending = self.loaded.engine.take_window_intents();
        return_if!(pending.is_empty() => false);
        let mut meta = self.meta.0.lock().unwrap();
        let queue = &mut meta.appkit.windows.get_or_insert_default().pending;
        let first = queue.is_empty();
        queue.extend(pending);
        first
    }
}

worker_ffi! {
    /// # Safety
    /// Main owns the session and writable out parameters. Only main replaces the
    /// output strings. Their storage remains valid until the next take or teardown.
    #[cfg(all(exact_host_appkit, exact_core_product))]
    unsafe fn exact_worker_take_window_intent(
        &session,
        url: *mut *const u8,
        url_len: *mut usize,
        target: *mut *const u8,
        target_len: *mut usize,
        flag: *mut bool,
        epoch: *mut u64,
    ) -> u32 {
        let mut meta = session.meta.0.lock().unwrap();
        let_or_return!(Some(windows) = meta.appkit.windows.as_mut() => 0);
        exact_apple_session::write_window_intent_out(
            &mut windows.output,
            windows.pending.pop_front(),
            url,
            url_len,
            target,
            target_len,
            flag,
            epoch,
        )
    }
}

#[cfg(exact_host_appkit)]
pub(super) fn apply_window(
    core: &mut WorkerCore,
    event: exact_engine_worker::WindowEvent,
) -> Verdict {
    use exact_engine_worker::WindowEvent;
    #[cfg(exact_native)]
    if let WindowEvent::ScrollGeometry(revision, id, edges) = event {
        // Observing a clip is neither a resize nor a new user input.
        return core
            .loaded
            .engine
            .update_scroll_geometry(revision, id, edges);
    }
    core.new_input();
    #[cfg(exact_native)]
    if matches!(event, WindowEvent::Owner(_, None)) {
        core.requests.clears += 1;
    }
    let result = match event {
        #[cfg(exact_native)]
        WindowEvent::ResizeWithInsets(viewport, insets, window) => {
            core.apply_pending_fixtures();
            core.advance_loader_clock();
            match window {
                Some(w) => core
                    .loaded
                    .engine
                    .resize_with_window_insets(viewport, insets, *w),
                None => core.loaded.engine.resize_with_insets(viewport, insets),
            }
        }
        #[cfg(exact_native)]
        // A pop or reuse can commit while this report waits in the queue.
        WindowEvent::Owner(id, _)
        | WindowEvent::Sheet(id, _, _)
        | WindowEvent::Column(id, _, _)
        | WindowEvent::Inspector(_, id, _)
            if core.loaded.engine.node_generation(id.node) != Some(id.generation) =>
        {
            return Verdict::StaleGeneration;
        }
        #[cfg(exact_native)]
        WindowEvent::Owner(id, sample) => core.loaded.engine.update_owner(id, sample),
        #[cfg(exact_native)]
        WindowEvent::Sheet(id, sample, geometry) => {
            core.loaded.engine.update_sheet(id, sample, *geometry)
        }
        #[cfg(exact_native)]
        WindowEvent::Inspector(visit, id, attached) => {
            core.loaded.engine.attach_inspector(visit, id, attached)
        }
        #[cfg(exact_native)]
        WindowEvent::Column(id, sample, geometry) => core
            .loaded
            .engine
            .update_column(id, sample, geometry.0, geometry.1),
        #[cfg(exact_native)]
        WindowEvent::PlaceLists(pixel) => {
            core.loaded.engine.set_list_placement(true, pixel);
            return Verdict::Accepted;
        }
        WindowEvent::TextScale(scale) => core.loaded.engine.set_text_scale(scale),
        WindowEvent::Page {
            focused,
            kept,
            restores,
        } if exact_apple_session::PAGE_LINKED => {
            return match core.loaded.engine.set_window_page(focused, kept, restores) {
                Verdict::Accepted => core.run(),
                other => other,
            };
        }
        #[cfg(exact_native)]
        WindowEvent::PresentedDialogs(open) => {
            core.loaded.engine.set_presented_dialogs(&open);
            return Verdict::Accepted;
        }
        _ => return Verdict::AppRefused,
    };
    core.finish_resize(result)
}

impl WorkerSession {
    // Read only the displayed frame. The worker may already have staged the next one.
    fn frame_value<T: Default>(&self, read: impl FnOnce(&Frame) -> T) -> T {
        let meta = self.meta.0.lock().unwrap();
        meta.appkit.visible.as_deref().map(read).unwrap_or_default()
    }

    fn post_window(
        &mut self,
        name: &str,
        (refused, full): (i32, i32),
        send: impl FnOnce(&Worker<WorkerCore>) -> Result<u64, Verdict>,
    ) -> i32 {
        let_or_return!(Some(worker) = &self.worker => refused);
        match send(worker) {
            Ok(_) => 1,
            Err(Verdict::QueueFull) => full,
            Err(error) => {
                self.error = format!("{name} refused ({error:?})");
                refused
            }
        }
    }
}

worker_ffi! {
    /// # Safety
    /// The caller owns this live worker session on the main thread.
    #[cfg(exact_host_appkit)]
    unsafe fn exact_worker_text_scale(&mut session, scale: f32) -> i32 {
        session.post_window("text scale", (0, -1), |worker| worker.set_text_scale(scale))
    }

    /// # Safety
    /// The caller owns this live worker session on the main thread.
    #[cfg(exact_host_appkit)]
    unsafe fn exact_worker_window_page(&mut session, focused: bool, kept: bool, restores: u16) -> i32 {
        session.post_window("window page", (0, -1), |worker| {
            worker.set_window_page(focused, kept, restores)
        })
    }
}

#[cfg(exact_native)]
pub(super) enum WindowUpdate {
    Dialog(DialogCommand),
    Host((u32, u32)),
    Decision(exact_scene::NativeDecision),
    Menu(u64),
    Shortcut(u64),
}

#[cfg(all(exact_native, exact_host_appkit))]
#[derive(Default)]
pub(super) struct WindowRequests {
    clears: u64,
    pub(super) resized: bool,
    last_close: u64,
    aiming: Option<u64>,
    menu: Option<u64>,
    pub(super) shortcut: Option<u64>,
    projected_shortcut: Option<u64>,
    pub(super) probe_press: bool,
    in_flight: bool,
    #[cfg(any(exact_mac_selection, exact_mac_replacements))]
    pub(super) input_through: Option<u64>,
}

#[cfg(all(exact_native, exact_host_appkit))]
impl WorkerCore {
    pub(super) fn post_window_input(&mut self, event: Event) -> Verdict {
        // Each report sets the gesture it belongs to, as main does before a direct post.
        if let Event::Observed { record, .. } = &event {
            if record.kind == exact_scene::Observed::Scroll as u32 {
                self.loaded
                    .engine
                    .set_scroll_interactive(record.interaction != 0);
            }
        }
        let mut menu = None;
        if let Event::Back = event {
            let mut meta = self.meta.0.lock().unwrap();
            self.requests.probe_press = meta.appkit.probe_backs > 0;
            meta.appkit.probe_backs -= u32::from(self.requests.probe_press);
        }
        if let Event::Shown { input, .. } = &event {
            if let Event::Native { kind, request, .. } = **input {
                use exact_scene::NativeEvent;
                let request = (request != 0).then_some(request);
                match kind {
                    NativeEvent::Contextmenu => menu = request,
                    // An activated shortcut carries the ordered key request above its focus interval.
                    #[cfg(exact_mac_text_export)]
                    NativeEvent::Activate if request.is_some_and(|r| r >> 32 != 0) => {
                        self.requests.shortcut = request.map(|r| r >> 32);
                    }
                    // Even a stale listener must release the following key.
                    NativeEvent::Key if request.is_some() => self.requests.shortcut = request,
                    _ => {}
                }
            }
        }
        let verdict = self.post(event);
        if verdict == Verdict::Queued {
            self.requests.aiming = menu;
        } else {
            self.finish_press(verdict);
        }
        verdict
    }

    // An earlier press can disable or remove the target of one still in the queue.
    fn finish_press(&mut self, verdict: Verdict) {
        if std::mem::take(&mut self.requests.probe_press) && verdict != Verdict::Accepted {
            self.meta.0.lock().unwrap().appkit.dropped_presses += 1;
        }
    }

    pub(super) fn acknowledge_window(&mut self, ack: Acknowledgement) -> Verdict {
        let commands = match self.loaded.engine.acknowledge_dialogs(ack) {
            Ok(commands) => commands,
            Err(verdict) => return verdict,
        };
        self.requests.in_flight = false;
        let host = self.loaded.engine.take_acknowledged_host_commands(ack);
        let shortcut = self.requests.projected_shortcut.take().filter(|&request| {
            !commands.is_empty()
                || !host.is_empty()
                || self.meta.0.lock().unwrap().appkit.keys.finish(request)
        });
        let dialogs = commands.into_iter().map(WindowUpdate::Dialog);
        let effects = host.into_iter().flat_map(host_command_wire);
        self.publish_updates(
            dialogs
                .chain(effects.map(WindowUpdate::Host))
                .chain(shortcut.map(WindowUpdate::Shortcut)),
        );
        Verdict::Accepted
    }

    // A take with no revision can mean an older frame still awaits acknowledgement.
    // Release menus and keyboard input only after AppKit has applied the scene and focus.
    pub(super) fn finish_window_projection(&mut self, has_frame: bool) {
        if has_frame {
            // Acknowledge this shortcut with its own frame even if the next turn draws again.
            if let Some(request) = self.requests.shortcut.take() {
                self.requests.projected_shortcut = Some(request);
            }
            self.requests.in_flight = true;
            return;
        }
        if self.requests.in_flight {
            return;
        }
        // Command-only turns can wake AppKit before the mailbox is drained.
        // Cover only inputs consumed by this projection, never newer queued edits.
        #[cfg(any(exact_mac_selection, exact_mac_replacements))]
        if let Some(through) = self.requests.input_through.take() {
            self.meta.0.lock().unwrap().appkit.settle_edits(through);
        }
        // No older frame is holding up publication. A resize without
        // a visual delta must not suppress the next authored transition.
        self.requests.resized = false;
        self.refresh_displayed_frame();
        let host = self.loaded.engine.take_host_commands();
        let effects = host.into_iter().flat_map(host_command_wire);
        let menu = self.requests.menu.take().map(WindowUpdate::Menu);
        let key = self.requests.shortcut.take().map(WindowUpdate::Shortcut);
        self.publish_updates(effects.map(WindowUpdate::Host).chain(menu).chain(key));
    }

    pub(super) fn finish_window_input(&mut self, verdict: Verdict) {
        self.finish_press(verdict);
        if let Some(request) = self.requests.aiming.take() {
            self.requests.menu = (verdict == Verdict::Accepted).then_some(request);
        }
        let decision = self.loaded.engine.native_decision();
        if decision.request > self.requests.last_close {
            self.requests.last_close = decision.request;
            self.publish_updates([WindowUpdate::Decision(decision)]);
        }
    }

    // After acknowledgement, clearing an inspector or changing a padding source
    // can change the window's readings without publishing a scene.
    fn refresh_displayed_frame(&mut self) {
        let Some(last) = &mut self.last_frame else {
            return;
        };
        let mut changed = None;
        for (index, &(node, previous)) in last.clearance.iter().enumerate() {
            let Some(next) = self.loaded.engine.navigation_clearance(last.revision, node) else {
                // An incomplete set cannot replace the displayed readings.
                changed = None;
                break;
            };
            if next != previous {
                let rows = changed.get_or_insert_with(|| last.clearance.clone());
                Arc::make_mut(rows)[index].1 = next;
            }
        }
        if changed.is_none() && last.clears == self.requests.clears {
            return;
        }
        let frame = Arc::make_mut(last);
        frame.clears = self.requests.clears;
        if let Some(rows) = changed {
            frame.clearance = rows;
        }
        let mut meta = self.meta.0.lock().unwrap();
        let _previous = meta.appkit.visible.replace(last.clone());
        let wake = meta.wake.clone();
        drop(meta);
        if let Some(wake) = wake {
            wake.call();
        }
    }

    // Neither a successful acknowledgement nor a cancel decision needs a new frame.
    fn publish_updates(&self, updates: impl IntoIterator<Item = WindowUpdate>) {
        // Encoding a command can walk a whole string. Keep that work outside the main-thread lock.
        let batch: Vec<_> = updates.into_iter().collect();
        if batch.is_empty() {
            return;
        }
        let wake = {
            let mut meta = self.meta.0.lock().unwrap();
            if !meta.appkit.updates.is_empty() {
                meta.appkit.updates.extend(batch);
                return;
            }
            meta.appkit.updates = batch;
            meta.wake.clone()
        };
        if let Some(wake) = wake {
            wake.call();
        }
    }
}

worker_ffi! {
    /// # Safety
    /// The caller owns the live session on the main thread.
    #[cfg(exact_native)]
    unsafe fn exact_worker_key_needs_wake(&worker, request: u64) -> bool {
        let mut meta = worker.meta.0.lock().unwrap();
        meta.appkit.keys.needs_wake(request)
    }

    /// # Safety
    /// Main supplies the live session, target and authority of the displayed shortcut.
    #[cfg(all(exact_native, exact_host_appkit))]
    unsafe fn exact_worker_shortcut(
        &mut worker,
        target: *const Target,
        shown: *const ShownIdentity,
        request: u64,
    ) -> bool {
        match worker.queue_signal(WorkerSignal::Shortcut(*target, *shown, request)) {
            Ok(_) => true,
            Err(v) => {
                worker.error = format!("worker shortcut {v:?}");
                false
            }
        }
    }
}

#[cfg(exact_mac_replacements)]
pub struct WindowBatch {
    _hold: exact_engine_worker::RevisionHold<WorkerCapability>,
}

/// # Safety
/// Main owns the live session. Release the batch even if a command closes its window.
#[cfg(exact_mac_replacements)]
#[no_mangle]
pub unsafe extern "C" fn exact_worker_hold_revisions(raw: *mut c_void) -> Option<Box<WindowBatch>> {
    let worker = (&*raw.cast::<WorkerSession>()).worker.as_ref()?;
    Some(Box::new(WindowBatch {
        _hold: worker.hold_revisions(),
    }))
}

#[cfg(exact_mac_replacements)]
#[no_mangle]
pub extern "C" fn exact_worker_finish_window_updates(_batch: Box<WindowBatch>) {}

worker_ffi! {
    /// # Safety
    /// Main owns the worker session. The receiver only copies updates during the call.
    /// A non-null, readable receipt selects just the instant reveals for that scene.
    /// Kind zero carries a dialog command (request zero) or a close decision.
    /// Kind 4 releases a context menu request. Host commands include text commands 61 to 73.
    /// Kind 9 releases input following a keyboard shortcut.
    #[cfg(all(exact_native, exact_host_appkit))]
    unsafe fn exact_worker_take_window_updates(
        &session,
        shown: *const Acknowledgement,
        ctx: *mut c_void,
        receive: extern "C" fn(*mut c_void, u32, u32, u32, u64, u32, u32, u32),
    ) {
        if let Some(ack) = shown.as_ref() {
            let wire = session.meta.0.lock().unwrap().appkit.take_reveals(*ack);
            for (kind, arg) in wire {
                receive(ctx, kind, arg, 0, 0, 0, 0, 0);
            }
            return;
        }
        let updates = std::mem::take(&mut session.meta.0.lock().unwrap().appkit.updates);
        for update in updates {
            match update {
                WindowUpdate::Host((kind, arg)) => receive(ctx, kind, arg, 0, 0, 0, 0, 0),
                WindowUpdate::Menu(request) => receive(ctx, 4, 0, 0, request, 0, 0, 0),
                WindowUpdate::Shortcut(request) => receive(ctx, 9, 0, 0, request, 0, 0, 0),
                WindowUpdate::Dialog(c) => {
                    let (action, generation, source, mount) = c.native_arguments();
                    receive(ctx, 0, c.target, action, 0, generation, source, mount)
                }
                WindowUpdate::Decision(d) => {
                    receive(ctx, 0, d.node, d.allowed, d.request, d.generation, 0, 0)
                }
            }
        }
    }

    /// # Safety
    /// The session is live. A nonempty stack supplies count readable node IDs.
    #[cfg(exact_native)]
    unsafe fn exact_worker_set_presented_dialogs(
        &mut session,
        nodes: *const u32,
        count: usize,
    ) -> i32 {
        session.post_window("dialog stack", (0, -1), |worker| {
            let open = if count == 0 {
                Vec::new()
            } else {
                slice::from_raw_parts(nodes, count).to_vec()
            };
            worker.set_presented_dialogs(open)
        })
    }
}

#[cfg(exact_mac_reader)]
use reader::Readers;
#[cfg(exact_mac_reader)]
pub(super) use reader::{reader_target, ReaderSize};
#[cfg(exact_mac_reader)]
mod reader {
    use super::*;

    #[derive(Clone, PartialEq)]
    struct Document {
        since: u64,
        generation: u32,
        number: u32,
        source: Arc<str>,
    }

    #[derive(Clone, Default)]
    pub(super) struct Readers {
        session: u64,
        revision: u64,
        documents: Arc<BTreeMap<u32, Document>>,
    }

    impl Readers {
        pub(super) fn project(engine: &CoreEngine, previous: Option<&Frame>, r: &Revision) -> Self {
            let previous = previous.filter(|f| f.readers.session == r.header.session);
            let mut next = Self {
                session: r.header.session,
                revision: r.header.revision,
                documents: previous
                    .filter(|_| r.header.whole == 0)
                    .map(|f| f.readers.documents.clone())
                    .unwrap_or_default(),
            };
            if !next.documents.is_empty() {
                for removed in &r.removals {
                    if removed.table == exact_scene::Table::Node as u32
                        || removed.table == exact_scene::Table::WebViewSource as u32
                    {
                        let id = removed.key as u32;
                        if next.documents.contains_key(&id) {
                            Arc::make_mut(&mut next.documents).remove(&id);
                        }
                    }
                }
                for node in &r.nodes {
                    if next
                        .documents
                        .get(&node.node)
                        .is_some_and(|d| d.generation != node.generation)
                    {
                        next.update(engine, previous, node.node);
                    }
                }
            }
            for row in &r.webview_sources {
                next.update(engine, previous, row.node);
            }
            next
        }

        fn update(&mut self, engine: &CoreEngine, previous: Option<&Frame>, node: u32) {
            if let Some((target, number, source)) = engine.webview_grant(node) {
                let since = previous
                    .and_then(|frame| frame.readers.documents.get(&node))
                    .filter(|d| {
                        d.generation == target.generation
                            && d.number == number
                            && d.source == source
                    })
                    .map_or(self.revision, |d| d.since);
                let doc = Document {
                    since,
                    generation: target.generation,
                    number,
                    source,
                };
                if self.documents.get(&node) != Some(&doc) {
                    Arc::make_mut(&mut self.documents).insert(node, doc);
                }
            } else if self.documents.contains_key(&node) {
                Arc::make_mut(&mut self.documents).remove(&node);
            }
        }

        fn lookup(&self, session: u64, target: Target) -> Option<&Document> {
            let doc = self.documents.get(&target.node)?;
            (session == self.session
                && target.revision >= doc.since
                && target.revision <= self.revision
                && target.generation == doc.generation)
                .then_some(doc)
        }
    }

    pub(crate) fn reader_target(input: &Event) -> Option<Target> {
        use exact_scene::NativeEvent;
        let Event::Native { target, kind, .. } = input else {
            return None;
        };
        match kind {
            NativeEvent::Message | NativeEvent::Load | NativeEvent::Close => Some(*target),
            #[cfg(exact_reader_links)]
            NativeEvent::Navigate => Some(*target),
            _ => None,
        }
    }

    impl Projection {
        pub(crate) fn has_reader(&self, target: Target) -> bool {
            self.visible.as_ref().is_some_and(|frame| {
                let readers = &frame.readers;
                readers.lookup(readers.session, target).is_some()
            })
        }
    }

    impl WorkerCore {
        pub(crate) fn reader_event_current(&self, input: &Event) -> bool {
            let_or_return!(Some(target) = reader_target(input) => true);
            let (session, source) = {
                let meta = self.meta.0.lock().unwrap();
                let_or_return!(Some(frame) = meta.appkit.visible.as_ref() => false);
                let readers = &frame.readers;
                return_if!(!readers.documents.contains_key(&target.node) => true);
                let_or_return!(Some(doc) = readers.lookup(readers.session, target) => false);
                (readers.session, doc.source.clone())
            };
            self.loaded
                .engine
                .webview_source_matches(session, target, &source)
        }
    }

    pub(crate) struct ReaderSize {
        session: u64,
        target: Target,
        document: Document,
        width: f32,
        height: f32,
    }

    impl ReaderSize {
        pub(crate) fn apply(self, engine: &mut CoreEngine) -> Verdict {
            if engine.webview_size_for_source(
                self.session,
                self.target,
                self.document.number,
                &self.document.source,
                self.width,
                self.height,
            ) {
                Verdict::Accepted
            } else {
                Verdict::Dropped
            }
        }
    }

    worker_ffi! {
        /// # Safety
        /// Main owns the live worker session and target is readable.
        unsafe fn exact_worker_webview_policy(&worker, session: u64, target: *const Target) -> u32 {
            worker.frame_value(|frame| {
                frame
                    .readers
                    .lookup(session, *target)
                    .map_or(0, |doc| doc.number)
            })
        }

        /// # Safety
        /// The session and target are live. A full queue leaves the observation with the caller.
        unsafe fn exact_worker_webview_sizes(
            &worker,
            session: u64,
            target: *const Target,
            document: u32,
            width: f32,
            height: f32,
        ) -> i32 {
            let target = *target;
            let current = worker.frame_value(|frame| frame.readers.lookup(session, target).cloned());
            let_or_return!(Some(document) = current.filter(|doc| doc.number == document) => 0);
            let size = ReaderSize {
                session,
                target,
                document,
                width,
                height,
            };
            match worker.queue_signal(WorkerSignal::ReaderSize(size)) {
                Ok(_) => 1,
                Err(Verdict::QueueFull) => -1,
                Err(_) => 0,
            }
        }
    }
}

// Refusing a delta requests a full replacement. Reissuing the same rejected
// whole frame would wake AppKit forever. New input can make it presentable.
pub(super) enum Recovery {
    Ready,
    Whole,
    Waiting,
}

impl Recovery {
    pub(super) fn resume(&mut self) {
        *self = Self::Ready;
    }

    pub(super) fn refused(&mut self, verdict: Verdict) {
        if matches!(self, Self::Whole) && verdict == Verdict::Accepted {
            *self = Self::Waiting;
        }
    }
}

// Both operations hold the projection lock. A frame with no commands reaches
// AppKit before its acknowledgement, so it needs a wake only for waiting input.
#[cfg(any(exact_native, test))]
#[derive(Default)]
pub(super) struct KeyCompletion {
    ready: Option<u64>,
    waiting: Option<u64>,
}

#[cfg(any(exact_native, test))]
impl KeyCompletion {
    pub(super) fn needs_wake(&mut self, request: u64) -> bool {
        return_if!(self.ready == Some(request) => false);
        self.waiting = Some(request);
        true
    }

    pub(super) fn finish(&mut self, request: u64) -> bool {
        return_if!(self.waiting == Some(request) => true);
        self.ready = Some(request);
        false
    }
}

type FrameReveals = (Acknowledgement, Vec<(u32, u32)>);

#[derive(Default)]
pub(super) struct Projection {
    pub(super) edits: BTreeMap<u32, (u32, u64)>,
    #[cfg(all(exact_host_appkit, exact_native))]
    clears_sent: u64,
    #[cfg(all(exact_host_appkit, exact_core_product))]
    windows: Option<Box<WindowIntents>>,
    pub(super) pending: Option<Arc<Frame>>,
    pub(super) visible: Option<Arc<Frame>>,
    #[cfg(any(exact_native, test))]
    pending_reveals: Option<FrameReveals>,
    #[cfg(any(exact_native, test))]
    shown_reveals: Option<FrameReveals>,
    #[cfg(exact_native)]
    bound: Option<fn(exact_scene::NativeEvent, usize) -> Result<(), &'static str>>,
    #[cfg(exact_native)]
    pub(super) updates: Vec<WindowUpdate>,
    #[cfg(exact_native)]
    keys: KeyCompletion,
    #[cfg(all(exact_host_appkit, exact_native))]
    pub(super) probe_through: Sequence,
    #[cfg(all(exact_host_appkit, exact_native))]
    pub(super) probe_backs: u32,
    #[cfg(all(exact_host_appkit, exact_native))]
    dropped_presses: u32,
    #[cfg(exact_mac_calls)]
    pub(super) calls: Vec<Call<<CoreEngine as Engine>::Capability>>,
    #[cfg(all(exact_mac_calls, exact_app_http))]
    pub(super) retired: Vec<Ticket>,
    #[cfg(exact_mac_modules)]
    pub(super) modules: modules::Projection,
}

#[derive(Clone, Default)]
pub(super) struct Frame {
    #[cfg(all(exact_host_appkit, exact_native))]
    resized: bool,
    #[cfg(all(exact_host_appkit, exact_native))]
    clears: u64,
    #[cfg(all(exact_host_appkit, exact_native))]
    column: exact_apple_session::ColumnRectC,
    #[cfg(all(exact_host_appkit, exact_native))]
    scroll_targets: Arc<[(ContentOwnerId, u8, Option<ScrollMeasurement>)]>,
    #[cfg(exact_host_appkit)]
    pub(super) list_rows: Arc<[(u32, exact_apple_session::ListRows)]>,
    #[cfg(all(exact_core_product, exact_tier2_text))]
    fonts: exact_apple_session::tier2_text::appkit::DrawFonts,
    has_lists: bool,
    pub(super) quiet: Arc<[(u32, (f64, f64))]>,
    #[cfg(exact_native)]
    revision: u64,
    #[cfg(exact_native)]
    cover: bool,
    #[cfg(exact_native)]
    clearance: Arc<[(u32, exact_apple_session::NavigationClearance)]>,
    pub(super) shown: Option<ShownIdentity>,
    #[cfg(exact_mac_reader)]
    readers: Readers,
    #[cfg(test)]
    pub(super) identifier_visits: usize,
    fixed_identifiers: bool,
    reader_stamp: Option<(u64, u64)>,
    stamp: Option<(u64, u64)>,
    rows: Option<Arc<IdentifierRows>>,
}

// The ordered set of live scroll nodes supplies both the list and quiet rows.
pub(super) fn lookup<T>(rows: &[(u32, T)], node: u32) -> Option<&T> {
    let index = rows.binary_search_by_key(&node, |r| r.0).ok()?;
    Some(&rows[index].1)
}

// Read each row once. Copy the matching prefix only on the first difference.
pub(super) fn project<T: Copy + PartialEq>(
    prior: Option<&Arc<[T]>>,
    mut rows: impl Iterator<Item = T>,
) -> Arc<[T]> {
    let old = prior.map_or(&[][..], |p| p.as_ref());
    let mut matched = 0;
    for row in rows.by_ref() {
        if old.get(matched) != Some(&row) {
            let (lower, _) = rows.size_hint();
            let mut out = Vec::with_capacity(old.len().max(matched + 1 + lower));
            out.extend_from_slice(&old[..matched]);
            out.push(row);
            out.extend(rows);
            return Arc::from(out);
        }
        matched += 1;
    }
    match prior {
        Some(prev) if matched == prev.len() => prev.clone(),
        _ if matched == 0 => Arc::default(),
        _ => old[..matched].into(),
    }
}

impl Frame {
    #[cfg(test)]
    pub(super) fn shares_identifiers(&self, other: &Self) -> bool {
        self.stamp == other.stamp
            && Arc::ptr_eq(self.rows.as_ref().unwrap(), other.rows.as_ref().unwrap())
    }
}

/// # Safety
/// The picker row and UTF-8 buffer are readable for this call.
#[cfg(all(exact_native, any(not(exact_core_product), exact_date_input)))]
#[no_mangle]
pub unsafe extern "C" fn exact_worker_picker_accepts(
    kind: u32,
    bounds: *const exact_scene::FormControl,
    bytes: *const u8,
    len: usize,
) -> bool {
    let_or_return!(Some(kind) = exact_scene::Kind::of(kind) => false);
    exact_apple_session::captured_session::read(bytes, len)
        .is_ok_and(|text| CoreEngine::picker_accepts(kind, text, &*bounds))
}

worker_ffi! {
    /// # Safety
    /// The AppKit thread supplies its live worker handle and uses the returned
    /// CTFont only until it takes the next frame or closes this window.
    #[cfg(all(exact_core_product, exact_tier2_text))]
    unsafe fn exact_worker_font_ref(&s, face: u32, size_bits: u32) -> *const c_void {
        s.frame_value(|frame| frame.fonts.get(face, size_bits))
    }
}

impl Projection {
    pub(super) fn settle_edits(&mut self, through: u64) {
        self.edits.retain(|_, (_, sequence)| *sequence > through);
    }

    pub(super) fn take(&mut self) -> (Option<Arc<Frame>>, Option<FrameReveals>) {
        let old = std::mem::replace(&mut self.visible, self.pending.take());
        #[cfg(any(exact_native, test))]
        let reveals = std::mem::replace(&mut self.shown_reveals, self.pending_reveals.take());
        #[cfg(not(any(exact_native, test)))]
        let reveals = None;
        (old, reveals)
    }

    #[cfg(any(exact_native, test))]
    pub(super) fn stage_reveals(
        &mut self,
        ack: Acknowledgement,
        wire: Vec<(u32, u32)>,
    ) -> Option<FrameReveals> {
        std::mem::replace(
            &mut self.pending_reveals,
            (!wire.is_empty()).then_some((ack, wire)),
        )
    }

    #[cfg(any(exact_native, test))]
    pub(super) fn take_reveals(&mut self, ack: Acknowledgement) -> Vec<(u32, u32)> {
        self.shown_reveals
            .take_if(|(shown, _)| *shown == ack)
            .map(|(_, wire)| wire)
            .unwrap_or_default()
    }
}

impl WorkerCore {
    // The one-in-flight rule keeps this table pinned until the presenter
    // finishes applying and acknowledges or refuses the revision.
    pub(super) fn prepare_frame(&mut self, revision: &Revision, scrolls_changed: bool) {
        self.recovery = if revision.header.whole != 0 {
            Recovery::Whole
        } else {
            Recovery::Ready
        };
        let engine = &mut self.loaded.engine;
        let visible = self.last_frame.as_deref();
        let shown = Some(engine.shown_identity());
        let prior = visible.filter(|frame| revision.header.whole == 0 && frame.shown == shown);
        let has_lists = prior.map_or_else(
            || exact_apple_session::plan_has_list(engine.plan()),
            |frame| frame.has_lists,
        );
        // A list can remeasure rows without changing its scroll node. Ordinary
        // scrolls depend only on the mounted site and its scroll handler.
        let nodes = self.live_scroll_nodes.iter().copied();
        let quiet = if let Some(frame) = prior.filter(|_| !has_lists && !scrolls_changed) {
            frame.quiet.clone()
        } else {
            project(
                prior.map(|f| &f.quiet),
                nodes
                    .clone()
                    .filter_map(|id| Some((id, engine.scroll_quiet_interval(id)?))),
            )
        };
        let mut names = Frame {
            #[cfg(all(exact_host_appkit, exact_native))]
            resized: std::mem::take(&mut self.requests.resized),
            #[cfg(all(exact_host_appkit, exact_native))]
            clears: self.requests.clears,
            #[cfg(all(exact_host_appkit, exact_native))]
            column: inspector::project(engine),
            #[cfg(all(exact_host_appkit, exact_native))]
            scroll_targets: {
                let mut cursor = 0;
                project(
                    prior.map(|f| &f.scroll_targets),
                    std::iter::from_fn(|| engine.next_projected_scroll_geometry(&mut cursor)),
                )
            },
            #[cfg(exact_mac_reader)]
            readers: Readers::project(engine, visible, revision),
            #[cfg(all(exact_core_product, exact_tier2_text))]
            fonts: visible.map(|frame| frame.fonts.clone()).unwrap_or_default(),
            shown,
            has_lists,
            quiet,
            #[cfg(exact_host_appkit)]
            list_rows: project(
                prior.map(|f| &f.list_rows),
                nodes
                    .take_while(|_| has_lists)
                    .filter_map(|id| Some((id, engine.list_rows(id)?))),
            ),
            #[cfg(exact_native)]
            revision: revision.header.revision,
            #[cfg(exact_native)]
            cover: engine.viewport_cover(),
            #[cfg(exact_native)]
            clearance: project(
                prior.map(|f| &f.clearance),
                engine.navigation_scroll_clearances().into_iter(),
            ),
            #[cfg(test)]
            identifier_visits: 0,
            fixed_identifiers: false,
            reader_stamp: None,
            stamp: None,
            rows: None,
        };
        #[cfg(all(exact_core_product, exact_tier2_text))]
        names.fonts.project(engine, revision);
        names.project_identifiers(engine, prior);
        // A second main-thread wake can paint the selection a row past its
        // scroll margin. Publish the instant reveal with the row it positions.
        #[cfg(all(exact_native, exact_host_appkit))]
        let (ack, wire) = {
            let h = revision.header;
            let ack = Acknowledgement::new(h.session, h.revision, h.generation);
            let wire = engine
                .take_frame_reveals(ack)
                .into_iter()
                .flat_map(host_command_wire)
                .collect();
            (ack, wire)
        };
        let next = Arc::new(names);
        self.last_frame = Some(next.clone());
        let mut meta = self.meta.0.lock().unwrap();
        #[cfg(all(exact_native, exact_host_appkit))]
        let _old_reveals = meta.appkit.stage_reveals(ack, wire);
        let _old_frame = meta.appkit.pending.replace(next);
        drop(meta);
    }

    #[cfg(all(exact_mac_calls, not(exact_mac_modules)))]
    pub(super) fn publish_calls(&mut self) {
        let calls = self.loaded.engine.take_calls();
        if calls.is_empty() {
            return;
        }
        // A request may have no accompanying visual revision.
        let wake = {
            let mut meta = self.meta.0.lock().unwrap();
            meta.appkit.calls.extend(calls);
            meta.wake.clone()
        };
        if let Some(wake) = wake {
            wake.call();
        }
    }
}

worker_ffi! {
    /// Take dropped probe presses and mark whether main is posting a group.
    /// # Safety
    /// The main thread owns the live session.
    #[cfg(all(exact_host_appkit, exact_native))]
    unsafe fn exact_worker_take_dropped_presses(&s, posting: bool) -> u32 {
        let mut meta = s.meta.0.lock().unwrap();
        // Main posts the group synchronously. Exclude clicks that arrive while it waits.
        meta.appkit.probe_through = if posting {
            Sequence::MAX
        } else {
            meta.pending_shown.back().map_or(0, |&(sequence, _)| sequence)
        };
        std::mem::take(&mut meta.appkit.dropped_presses)
    }

    /// Older frames must not replace newer native text or reset its undo history.
    /// # Safety
    /// The main thread owns the live session.
    unsafe fn exact_worker_field_settled(&s, node: u32, generation: u32) -> bool {
        let meta = s.meta.0.lock().unwrap();
        !matches!(meta.appkit.edits.get(&node), Some(&(g, _)) if g == generation)
    }

    /// The store can be idle while an edit is still turning into a checkpoint.
    /// Saves include outstanding native requests. Opening keys only need local turns.
    /// # Safety
    /// The main thread owns the live session.
    unsafe fn exact_worker_settled(&s, _modules: bool) -> bool {
        if !s.error.is_empty()
            || !s.pending_replies.is_empty()
            || !s.worker.as_ref().is_some_and(|worker| worker.is_settled())
        {
            return false;
        }
        let meta = s.meta.0.lock().unwrap();
        #[cfg(exact_mac_modules)]
        return_if!(_modules && !meta.appkit.modules.settled() => false);
        #[cfg(exact_mac_calls)]
        return_if!(!meta.appkit.calls.is_empty() => false);
        // A focus command can still commit another field after the frame is acknowledged.
        #[cfg(exact_native)]
        return_if!(!meta.appkit.updates.is_empty() => false);
        !meta.closed && meta.error.is_none() && meta.appkit.pending.is_none()
    }
}

/// # Safety
/// The session and application worker are live and belong to this window.
#[cfg(exact_mac_calls)]
#[no_mangle]
pub unsafe extern "C" fn exact_worker_mac_calls_pump(
    raw: *mut c_void,
    session: *mut c_void,
) -> bool {
    let s = &mut *session.cast::<WorkerSession>();
    let_or_return!(Some(worker) = &s.worker => false);
    #[cfg(exact_mac_modules)]
    if exact_apple_session::mac_calls::take_worker_modules(raw, |push| {
        push(&mut s.meta.0.lock().unwrap().appkit.modules.inbox);
    }) {
        worker.mailbox().request_revision();
    }
    #[cfg(exact_app_http)]
    let retired = std::mem::take(&mut s.meta.0.lock().unwrap().appkit.retired);
    let result = exact_apple_session::mac_calls::exchange_worker_calls(
        raw,
        #[cfg(exact_app_http)]
        &retired,
        |answers| {
            for (cap, reply) in answers {
                let info = CoreEngine::info(&cap);
                let token = WorkerCapability {
                    ticket: info.ticket,
                    info,
                    app_call: Some(cap),
                    #[cfg(exact_mac_modules)]
                    module: None,
                };
                s.pending_replies.push_back((token, reply));
            }
            if !s.pending_replies.is_empty() {
                worker
                    .deliver_pending(&mut s.pending_replies)
                    .map_err(|e| format!("app reply refused: {e:?}"))?;
            }
            Ok(std::mem::take(&mut s.meta.0.lock().unwrap().appkit.calls))
        },
    );
    if let Err(error) = result {
        s.error = error;
        return false;
    }
    true
}

#[cfg(exact_native)]
pub(super) fn install_inputs(
    mut engine: CoreEngine,
    meta: &Arc<(Mutex<PublishedMeta>, Condvar)>,
) -> Result<CoreEngine, String> {
    engine.select_dialog_commands()?;
    engine.install_key_receiver();
    engine.install_hover_receiver();
    engine.install_field_policy();
    engine.install_field_submit();
    meta.0.lock().unwrap().appkit.bound = engine.key_payload_bound();
    Ok(engine)
}

/// # Safety
/// The caller owns this live worker session on the main thread.
#[cfg(exact_native)]
#[no_mangle]
pub unsafe extern "C" fn exact_worker_resize_with_insets(
    raw: *mut c_void,
    width: f32,
    height: f32,
    font: f32,
    insets: SafeAreaInsets,
) -> i32 {
    post_viewport(raw, host_viewport(width, height, font), insets, None)
}

#[cfg(exact_native)]
exact_apple_session::appkit_window_entries!(
    "exact_worker_",
    exact_worker_resize_with_window_insets,
    exact_worker_resize_with_window_insets_and_scheme,
    post_viewport
);

#[cfg(exact_native)]
unsafe fn post_viewport(
    raw: *mut c_void,
    viewport: Viewport,
    insets: SafeAreaInsets,
    window: impl Into<Option<WindowInsets>>,
) -> i32 {
    let session = &mut *raw.cast::<WorkerSession>();
    let status = session.post_window("viewport update", (-1, -2), |worker| {
        worker.resize_with_window_insets(viewport, insets, window.into())
    });
    if status == 1 {
        session.viewport_height = f64::from(viewport.height).max(200.);
    }
    status
}

worker_ffi! {
    /// # Safety
    /// The session and shown target are live. The value is readable and queued is writable.
    #[cfg(exact_native)]
    unsafe fn exact_worker_native(
        &mut s,
        target: *const Target,
        identity: *const ShownIdentity,
        kind: u32,
        request: u64,
        value: *const u8,
        len: usize,
        queued: *mut bool,
    ) -> bool {
        *queued = false;
        let (bound, _shown_rev) = {
            let meta = s.meta.0.lock().unwrap();
            (
                meta.appkit.bound,
                meta.appkit.visible.as_ref().map(|frame| frame.revision),
            )
        };
        match exact_apple_session::captured_session::native_input(
            *target, kind, request, value, len, bound,
        ) {
            #[cfg(exact_mac_selection)]
            // A shared field editor can detach while a newer scene is being applied.
            Ok(Event::Native {
                target,
                kind:
                    exact_scene::NativeEvent::SelectionChange | exact_scene::NativeEvent::RangeReplacement,
                ..
            }) if _shown_rev != Some(target.revision) => false,
            Ok(input) => s.queue_input(*target, identity, input, queued),
            Err(error) => {
                s.error = error;
                false
            }
        }
    }

    /// # Safety
    /// The caller holds the live session and shown target. queued is writable.
    #[cfg(exact_native)]
    unsafe fn exact_worker_submit(
        &mut s,
        target: *const Target,
        identity: *const ShownIdentity,
        queued: *mut bool,
    ) -> bool {
        s.queue_input(*target, identity, Event::Submit { target: *target }, queued)
    }

    /// # Safety
    /// The caller owns this live worker session on the main thread.
    #[cfg(exact_native)]
    unsafe fn exact_worker_viewport_cover(&session) -> bool {
        session.frame_value(|frame| frame.cover)
    }

    /// The geometry flag belongs to the frame being placed. AppKit may
    /// already have queued a newer window size or safe area.
    ///
    /// # Safety
    /// The caller owns this live worker session on the main thread.
    #[cfg(all(exact_host_appkit, exact_native))]
    unsafe fn exact_worker_frame_resized(&session) -> bool {
        session.frame_value(|frame| frame.resized)
    }

    /// # Safety
    /// The session is live and out is writable for one clearance result.
    #[cfg(exact_native)]
    unsafe fn exact_worker_navigation_clearance(
        &session,
        revision: u64,
        node: u32,
        out: *mut exact_apple_session::NavigationClearance,
    ) -> bool {
        session.frame_value(|frame| {
            return_if!(frame.revision != revision => false);
            let entry = frame.clearance.iter().find(|(id, _)| *id == node);
            let_or_return!(Some((_, value)) = entry => false);
            *out = *value;
            true
        })
    }

    /// # Safety
    /// The caller owns the live AppKit worker. A non-null sample is readable
    /// for the call. Only the copied value reaches the engine thread.
    #[cfg(all(exact_native, exact_host_appkit))]
    unsafe fn exact_worker_update_owner(
        &mut session,
        owner: ContentOwnerId,
        sample: *const OwnerSample,
    ) -> i32 {
        let status = session.post_window("owner update", (-1, -2), |worker| {
            worker.update_owner(owner, sample.as_ref().copied())
        });
        if sample.is_null() && status > 0 {
            session.meta.0.lock().unwrap().appkit.clears_sent += 1;
        }
        status
    }

    /// # Safety
    /// The caller owns the live AppKit worker. Both reports are readable for this call.
    #[cfg(all(exact_native, exact_host_appkit))]
    unsafe fn exact_worker_update_sheet(
        &mut session,
        owner: ContentOwnerId,
        report: *const OwnerSample,
        geometry: *const exact_engine_api::SheetGeometry,
    ) -> i32 {
        let_or_return!((Some(&report), Some(&geometry)) = (report.as_ref(), geometry.as_ref()) => -1);
        session.post_window("sheet update", (-1, -2), |worker| {
            worker.update_sheet(owner, report, geometry)
        })
    }

    /// # Safety
    /// The session is live, cursor initialized, and all outputs writable.
    #[cfg(all(exact_native, exact_host_appkit))]
    unsafe fn exact_worker_next_scroll_geometry(
        &session,
        cursor: *mut usize,
        out: *mut ContentOwnerId,
        fields: *mut u8,
        prior: *mut ScrollMeasurement,
    ) -> i32 {
        let next = session.frame_value(|f| f.scroll_targets.get(*cursor).copied());
        let_or_return!(Some(target) = next => 0);
        *cursor += 1;
        exact_apple_session::write_scroll_target(target, out, fields, prior)
    }

    /// # Safety
    /// The caller owns this live worker and a non-null sample is readable.
    #[cfg(all(exact_native, exact_host_appkit))]
    unsafe fn exact_worker_update_scroll_geometry(
        &mut session,
        revision: u64,
        id: ContentOwnerId,
        sample: *const ScrollMeasurement,
    ) -> i32 {
        session.post_window("scroll geometry", (-1, -2), |worker| {
            worker.update_scroll_geometry(revision, id, sample.as_ref().copied())
        })
    }
}
