//! Presentation and retired frame storage for one session (LLP 1231).
use super::*;

pub(super) enum Aim {
    Element(Aimed, String),
    #[cfg(feature = "range-text")]
    Replace(String, Box<crate::TextReplacement>),
    #[cfg(feature = "list-seek")]
    Row(Vec<Value>, Option<Correction>),
}

#[cfg(feature = "list-seek")]
pub(super) struct Correction {
    pub(super) list: (u32, u32),
    focus_from: Option<(Option<u32>, bool)>,
}

impl<
        C: Calls,
        H: Http,
        const DATA: bool,
        const EDITS: bool,
        const ROUTES: bool,
        const SELECT: u32,
    > Host<C, H, DATA, EDITS, ROUTES, SELECT>
where
    CoreEngine<DATA, EDITS, ROUTES, SELECT>: DataPath,
{
    pub(super) fn take_mail(&self) -> Vec<Mail> {
        #[cfg(feature = "paired-arrows")]
        if self.defer_replies {
            return Vec::new();
        }
        self.mailbox.take()
    }

    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn set_fold_geometry(&mut self, folded: bool, x: u32, width: u32) -> Result<(), String> {
        self.engine.set_fold_geometry(folded, x, width);
        self.settle()
    }

    pub fn request_close(&mut self) -> Result<bool, String> {
        self.prevented = false;
        if self.engine.dispatch_before_unload()? {
            self.settle()?;
        }
        Ok(self.closed || !self.prevented)
    }

    pub fn take_close(&mut self) -> bool {
        std::mem::take(&mut self.closed)
    }

    /// Refill a locally drawn list before resolving the press. Only the
    /// final state is frozen. The list program excludes scroll handlers.
    #[cfg(feature = "desktop")]
    pub(crate) fn press_after_scroll(
        &mut self,
        owner: u32,
        generation: u32,
        positions: [Option<ScrollPosition>; 2],
        index: usize,
        key: &exact_core_plan::lists::program::RowKey,
    ) -> Result<Option<(u32, u32)>, String> {
        if !self.has_scroller(owner) {
            return Ok(None);
        }
        for position in positions.into_iter().flatten() {
            if self.post_scroll(owner, position) {
                self.drain_input();
            }
        }
        let target = self.engine.list_press_target(owner, generation, index, key);
        if let Some((node, _)) = target {
            self.prevented = false;
            self.engine.post(Event::Press { node });
        }
        self.settle_from(target.is_some())?;
        Ok(target)
    }

    /// Whether the page is dark, by the app's choice or else the system's.
    pub fn dark(&self) -> bool {
        self.palette().dark
    }

    fn palette(&self) -> crate::paint::Palette {
        crate::paint::Palette {
            #[cfg(not(feature = "web-links"))]
            dark: self.dark,
            #[cfg(feature = "web-links")]
            dark: self.scheme.unwrap_or(self.dark),
            #[cfg(feature = "contrast")]
            contrast: self.contrast,
            ..Default::default()
        }
    }

    /// Recheck covering panels before the next paint. Their opacity
    /// can change even when layout and the engine revision stay put.
    pub fn set_dark(&mut self, dark: bool) {
        if self.dark != dark {
            self.dark = dark;
            self.recolour();
        }
    }

    /// Show the system's colours in place of the app's, or stop.
    #[cfg(feature = "contrast")]
    pub fn set_contrast(&mut self, contrast: Option<crate::paint::Contrast>) {
        if self.contrast != contrast {
            self.contrast = contrast;
            self.recolour();
        }
    }

    fn recolour(&mut self) {
        self.restore_panes();
        self.refresh_navigation();
        self.stale = true;
    }

    /// Resolve the same nested color scopes for a native control as for the frame.
    pub fn palette_at(&self, node: u32) -> crate::paint::Palette {
        self.palette()
            .at(&self.snapshot, &self.companion, Some(node))
    }

    /// Field background and text in RGBA order for a native dark editor.
    pub fn dark_field_colors(&self, node: u32) -> Option<(u32, u32)> {
        use exact_scene::ColourRole::{Field, FieldText};
        let colors = self.palette_at(node);
        if !colors.dark {
            return None;
        }
        Some((colors.role(Field)?, colors.role(FieldText)?))
    }

    pub(super) fn restore_panes(&mut self) {
        if self.engine.inactive_panes().is_some() {
            self.snapshot.restore_panes();
        }
    }

    pub(super) fn inactive_pane(&self, node: u32) -> bool {
        let owns = |root| root == node || self.inside(node, root);
        self.engine.inactive_panes().is_some() && self.snapshot.inactive_panes().any(owns)
    }

    pub(super) fn project_panes(&mut self) {
        if let Some(panes) = self.engine.inactive_panes() {
            self.snapshot.restore_panes();
            let dialogs = crate::paint::open_dialogs(&self.companion);
            let menus = self.menus.stack.iter().map(|m| m.root.node);
            self.snapshot.cover_panes(panes, dialogs.chain(menus));
            self.navigation
                .hidden
                .extend(self.snapshot.inactive_panes());
            self.focus = self.focus.filter(|&id| !self.inactive_pane(id));
        }
    }

    pub(super) fn refresh_navigation(&mut self) {
        let navigation =
            crate::navigation::Navigation::read(&self.snapshot, &self.companion, self.palette());
        if (navigation.visit, &navigation.panels)
            != (self.navigation.visit, &self.navigation.panels)
        {
            self.menus.dismiss(0);
            self.editor = None;
        } else {
            self.menus.refresh(&self.snapshot, &self.companion, |n| {
                navigation.covered(&self.snapshot, n)
            });
        }
        self.navigation = navigation;
        self.project_panes();
        self.navigation.back = self.engine.back_top_visit().is_some();
        if self.editor.as_ref().is_some_and(|e| {
            let field = e.field;
            self.inert(field.node)
                || self
                    .snapshot
                    .item(field.node)
                    .is_none_or(|i| i.node.generation != field.generation)
        }) {
            self.editor = None;
        }
    }

    pub(super) fn command(&mut self, name: &str, arguments: &[Value]) {
        #[cfg(feature = "range-text")]
        if self.native_aim.is_none() && name == "setRangeText" {
            use exact_core_engine::EditorCommand;
            if let Some((id, EditorCommand::Replace(edit))) = EditorCommand::read(name, arguments) {
                self.aimed.push(Aim::Replace(id, edit));
            }
            return;
        }
        #[cfg(feature = "commands")]
        if let Some((id, edit)) = exact_core_engine::EditorCommand::read(name, arguments) {
            self.aimed.push(Aim::Element(Aimed::Edit(edit), id));
            return;
        }
        let word = |at: usize| arguments.get(at).and_then(Value::as_str);
        match (name, word(0)) {
            #[cfg(all(target_os = "linux", feature = "signed-live"))]
            ("deliveryCheck", _) if arguments.is_empty() => self.delivery = Some(Request::Check),
            #[cfg(all(target_os = "linux", feature = "signed-live"))]
            ("deliveryActivate", _) if arguments.is_empty() => {
                self.delivery = Some(Request::Activate)
            }
            #[cfg(feature = "desktop-audio")]
            ("fastSeek", Some(id)) => {
                if let (Some(seek), [_, Value::Number(seconds)]) = (&self.seek, arguments) {
                    if seconds.is_finite() {
                        if let Some(track) = editor_node(&self.companion, id)
                            .and_then(|node| self.companion.audio.get(&node))
                        {
                            seek(track, *seconds);
                        }
                    }
                }
            }
            ("preventDefault", _) => self.prevented = true,
            ("close", None | Some("")) => self.closed = true,
            ("close", Some(dialog)) => {
                #[cfg(feature = "dialogs")]
                self.note_closed(dialog);
                self.engine.close_terminal_modal_silently(dialog);
            }
            #[cfg(feature = "web-links")]
            ("setScheme", Some(scheme)) => {
                self.scheme = match scheme {
                    "light" => Some(false),
                    "dark" => Some(true),
                    _ => None,
                };
                self.recolour();
            }
            ("blur", _) => {
                self.blur = self.editor.as_ref().map(|e| e.field);
                self.stale |= self.blur.is_some();
            }
            ("focus", Some(target)) => self
                .aimed
                .push(Aim::Element(Aimed::Focus, target.to_string())),
            #[cfg(feature = "list-seek")]
            ("scrollIntoView", Some(_)) if arguments.len() == 7 && self.native_aim.is_none() => {
                self.aimed.push(Aim::Row(arguments.to_vec(), None));
            }
            ("scrollIntoView", Some(target)) => {
                self.aimed
                    .push(Aim::Element(Aimed::Reveal, target.to_string()));
            }
            _ => {}
        }
    }

    /// A seek names a unique element in the committed action's input frame.
    /// The presenter must still verify the decoder load before seeking.
    #[cfg(feature = "desktop-audio")]
    pub fn on_media_seek(&mut self, seek: impl Fn(&crate::AudioTrack, f64) + 'static) {
        self.seek = Some(Box::new(seek));
    }

    /// A single native input consumes the last replacement for the presented scene.
    #[cfg(feature = "range-text")]
    pub fn take_replacement(&mut self) -> Option<(u32, Box<crate::TextReplacement>)> {
        self.replacement.take()
    }

    pub(super) fn apply_aims(&mut self) {
        for aim in std::mem::take(&mut self.aimed) {
            let (name, target) = match aim {
                Aim::Element(name, target) => (name, target),
                #[cfg(feature = "range-text")]
                Aim::Replace(id, edit) => {
                    self.replacement = editor_node(&self.companion, &id)
                        .filter(|&node| {
                            self.enabled(node) && self.editable(node) && !self.inert(node)
                        })
                        .map(|node| (node, edit));
                    continue;
                }
                #[cfg(feature = "list-seek")]
                Aim::Row(args, measured) => {
                    self.seek_row(args, measured);
                    continue;
                }
            };
            let node = match name {
                #[cfg(feature = "commands")]
                Aimed::Edit(_) => editor_node(&self.companion, &target),
                _ => self.find(&target),
            };
            let Some(node) = node else {
                #[cfg(feature = "list-seek")]
                if let (Aimed::Focus, Some(Aim::Row(args, Some(check)))) =
                    (name, self.aimed.last_mut())
                {
                    if args[1].as_str() == Some(&target) {
                        check.focus_from = Some((self.focus, self.ring));
                    }
                }
                continue;
            };
            if let Some(requests) = &mut self.native_aim {
                requests.push((node, name));
                self.stale = true;
                continue;
            }
            match name {
                Aimed::Focus => {
                    self.set_focus(Some(node));
                    self.reveal(node);
                }
                Aimed::Reveal => self.reveal(node),
                #[cfg(feature = "commands")]
                Aimed::Edit(_) => (),
            }
        }
    }

    #[cfg(feature = "list-seek")]
    fn seek_row(&mut self, args: Vec<Value>, measured: Option<Correction>) {
        let [list, key, block, _, _, outer, offset] = args.as_slice() else {
            return;
        };
        let Some(list) = list.as_str() else { return };
        let outer = (!matches!(outer, Value::Option(None))).then_some(outer);
        let Some((node, top, height)) = self.engine.display_row(list, key, outer) else {
            return;
        };
        let Some((clip, most)) = self.port(node) else {
            return;
        };
        let Some(item) = self.snapshot.item(node) else {
            return;
        };
        let list = (node, item.node.generation);
        if measured.as_ref().is_some_and(|check| check.list != list) {
            return;
        }
        let end = top + height - f64::from(clip.height);
        let wanted = match block.as_str() {
            Some("end") => end,
            Some("center") => (top + end) / 2.,
            Some("nearest") => f64::from(self.offset(node)).clamp(top.min(end), top.max(end)),
            _ => top + offset.as_number().unwrap_or(0.),
        };
        if wanted.is_finite() {
            let posted = self.scroll_to(node, wanted as f32, most);
            // A distant row and the end of its list can both be estimates.
            // Apply the same alignment once after measuring that window.
            if measured.is_none() && posted {
                let check = Correction {
                    list,
                    focus_from: None,
                };
                self.aimed.push(Aim::Row(args, Some(check)));
            } else if measured.and_then(|check| check.focus_from) == Some((self.focus, self.ring)) {
                let Some(row) = key.as_str().and_then(|id| self.find(id)) else {
                    return;
                };
                if self.inside(row, node) && self.enabled(row) && !self.inert(row) {
                    self.set_focus(Some(row));
                }
            }
        }
    }

    /// Register this session with the app before opening its URL.
    pub fn boot_window_measured(
        app: &Arc<ExactApp>,
        (id, url): (u64, &str),
        backends: (C, H),
        size: (u32, u32),
        links: Links,
        wake: impl Fn() + Send + Sync + 'static,
        platform: Box<dyn exact_scene::text::StyledPlatform>,
    ) -> Result<Self, String> {
        #[cfg(feature = "saved-state")]
        let settings = backends.0.settings();
        #[cfg(feature = "place")]
        let mut backends = backends;
        #[cfg(feature = "place")]
        let place = crate::place::reads_wall_clock(app.plan())
            .then(|| backends.0.place())
            .flatten()
            .map(crate::place::Clock::start)
            .transpose()?;
        let mut host = Self::start_measured(
            app.plan(),
            (id, url, |engine| {
                #[cfg(feature = "saved-state")]
                if let Some(settings) = settings {
                    engine.set_root_settings(settings);
                }
                #[cfg(feature = "place")]
                if let Some(clock) = &place {
                    let seed = std::hash::RandomState::new();
                    let seed = std::hash::BuildHasher::hash_one(&seed, id) as u32;
                    engine.update_host_facts(|facts| {
                        clock.apply(facts);
                        facts.seed = seed.into();
                    });
                }
                #[cfg(feature = "list-seek")]
                engine.deliver_list_seeks();
                engine.attach_app(app.clone(), id == 1, wake)
            }),
            backends.0,
            backends.1,
            size,
            links,
            platform,
        )?;
        #[cfg(feature = "place")]
        {
            host.place = place;
        }
        host.settle()?;
        Ok(host)
    }

    #[cfg(feature = "desktop-audio")]
    pub fn audio_event(
        &mut self,
        track: &crate::AudioTrack,
        event: crate::AudioEvent,
    ) -> Result<(), String> {
        self.engine.audio_event(track, event)?;
        self.settle()
    }

    /// Receive committed writes from the first turn of a press.
    /// The embedding must still verify its grant and foreground window.
    #[cfg(feature = "copy-output")]
    pub fn on_copy(&mut self, write: impl Fn(&str) + 'static) {
        self.copy = Some(Box::new(write));
    }

    /// Receive the address of a pressed link, or of an `openURL` in the first
    /// turn of a press. The embedding checks that its window has the person's
    /// attention.
    #[cfg(feature = "web-links")]
    pub fn on_browse(&mut self, browse: impl Fn(&str) + 'static) {
        self.browse = Some(Box::new(browse));
    }

    #[cfg(feature = "web-links")]
    pub(super) fn browse(&self, address: &str) {
        if let Some(browse) = self.browse.as_ref().filter(|_| crate::web_address(address)) {
            browse(address);
        }
    }

    /// Receive the first text save of a committed press. The embedding
    /// checks the grant, foreground window and chosen destination.
    #[cfg(feature = "text-export")]
    pub fn on_text_export(&mut self, export: impl Fn(&str, &str) + 'static) {
        self.export = Some(Box::new(export));
    }

    #[cfg(feature = "text-export")]
    pub(super) fn export_text(&self, commands: &[(String, Vec<Value>)]) {
        let Some(export) = &self.export else { return };
        let Some((_, args)) = commands.iter().find(|(name, _)| name == "saveFile") else {
            return;
        };
        if let [id, Value::Option(None), name, text] = args.as_slice() {
            if let (Some(_), Some(name), Some(text)) = (id.as_str(), name.as_str(), text.as_str()) {
                export(name, text);
            }
        }
    }

    pub(super) fn painted_focus(&self) -> (Option<u32>, Option<u32>) {
        let field = self.focus.filter(|&focus| self.editable(focus));
        let ring = self.focus.filter(|_| self.ring).or(field);
        (ring, field.filter(|_| self.keys == Keys::Keyboard))
    }

    /// Paint the session as it stands. The frame takes input once it is presented. The
    /// focus is shown where a key put it; where a pointer put it, only a field shows it.
    pub fn stage(&self) -> Painted {
        self.stage_with(|_, _, _| false)
    }

    pub(super) fn deliver_fetch(&mut self, capability: Capability, reply: Reply) {
        #[cfg(feature = "loopback")]
        if let Some(local) = &mut self.loopback {
            local.finished(&capability);
        }
        self.http.finished(&capability);
        #[cfg(feature = "post-attention")]
        let success = matches!(
            reply,
            Reply::Response {
                status: 200..=299,
                ..
            }
        );
        let _result = self.engine.deliver(&capability, reply);
        #[cfg(feature = "post-attention")]
        if let Some(a) = self.loopback.as_mut().and_then(|l| l.attention.as_mut()) {
            if a.ticket == Some(capability.ticket()) {
                a.ticket = None;
                a.ready = success
                    && _result == Verdict::Accepted
                    && self.engine.derive_by_name(a.success) == Some(&Value::Bool(true));
            }
        }
    }

    /// Check per-request consent at submission and the app's success
    /// condition when that same POST delivers its terminal response.
    #[cfg(feature = "post-attention")]
    pub fn post_attention(
        &mut self,
        gate: &'static str,
        success: &'static str,
    ) -> Result<(), String> {
        let local = self
            .loopback
            .as_mut()
            .ok_or("post attention requires loopback")?;
        let off = Some(&Value::Bool(false));
        if self.engine.slot_by_name(gate) != off || self.engine.derive_by_name(success) != off {
            return Err("post attention needs a boolean state and derive that start false".into());
        }
        local.attention = Some(crate::reads::PostAttention {
            gate,
            success,
            ticket: None,
            ready: false,
        });
        Ok(())
    }

    #[cfg(feature = "post-attention")]
    pub fn take_post_attention(&mut self) -> bool {
        self.loopback
            .as_mut()
            .and_then(|l| l.attention.as_mut())
            .is_some_and(|a| std::mem::take(&mut a.ready))
    }

    pub fn root_string(&self, name: &str) -> Option<&str> {
        self.engine.slot_by_name(name)?.as_str()
    }

    /// An action can retire a control while its last frame still awaits presentation.
    pub fn live_generation(&self, node: u32) -> Option<u32> {
        self.engine.node_generation(node)
    }

    /// Smooth resized stills, averaging a grid of samples for large reductions.
    #[cfg(feature = "smooth-pictures")]
    pub fn smooth_pictures_with(&mut self, pictures: Pictures) {
        self.pictures_with(pictures);
        self.sampling = crate::frame::Sampling::Smooth;
    }

    /// Ask for each source only until it has a picture, and again if it leaves and returns.
    #[cfg(all(feature = "smooth-pictures", feature = "web-reads"))]
    pub fn still_pictures_with(&mut self, pictures: Pictures) {
        self.stills = true;
        self.smooth_pictures_with(pictures);
    }

    /// A platform that returns true for a node draws its face over the frame.
    pub fn stage_with(&self, native: impl FnMut(u32, Kind, Rect) -> bool) -> Painted {
        self.stage_in(Vec::new(), native)
    }

    /// Paint into retired storage. The displayed pixels and input targets stay live.
    pub fn stage_in(
        &self,
        pixels: Vec<u32>,
        mut native: impl FnMut(u32, Kind, Rect) -> bool,
    ) -> Painted {
        self.stage_native(pixels, &mut native, |_| Effect::default())
    }

    pub fn stage_native(
        &self,
        pixels: Vec<u32>,
        native: &mut impl crate::paint::Native,
        effect: impl Fn(u32) -> Effect,
    ) -> Painted {
        self.stage_native_layers::<false>(pixels, native, None, effect)
    }

    pub fn stage_native_layers<const HARDWARE: bool>(
        &self,
        pixels: Vec<u32>,
        native: &mut impl crate::paint::Native,
        batch: Option<&mut Vec<crate::paint::Quad>>,
        effect: impl Fn(u32) -> Effect,
    ) -> Painted {
        paint_with::<HARDWARE>(
            &self.view(),
            self.sampling,
            &self.navigation,
            self.palette(),
            None,
            pixels,
            native,
            batch,
            &effect,
            None,
            Default::default(),
        )
    }

    /// Only for a presenter that samples the offsets on every committed turn.
    pub fn project_positions(&mut self) -> Option<()> {
        self.engine.project_positions()
    }

    pub fn presentation_offsets(&self) -> Option<(u64, &[(u32, i16, i16)])> {
        self.engine.presentation_offsets()
    }

    /// Draw without native controls or per-frame effects. Only a presented
    /// frame of this revision can supply offscreen input targets.
    pub fn stage_static_layers<'a, const HARDWARE: bool>(
        &self,
        pixels: Vec<u32>,
        quads: impl Into<Option<&'a mut Vec<crate::paint::Quad>>>,
    ) -> Painted {
        let previous = self.presented.as_ref().filter(|_| self.unshown.is_none());
        crate::paint::paint_static::<HARDWARE>(
            &self.view(),
            self.sampling,
            &self.navigation,
            self.palette(),
            pixels,
            quads.into(),
            previous,
        )
    }

    /// With a hardware clear, a nonempty batch carries only the dimensions
    /// of its base. An empty batch always carries the complete CPU image.
    pub fn stage_layers<const HARDWARE: bool>(
        &self,
        pixels: Vec<u32>,
        quads: &mut Vec<crate::paint::Quad>,
        effect: impl Fn(u32) -> Effect,
    ) -> Painted {
        self.stage_native_layers::<HARDWARE>(pixels, &mut |_, _, _| false, Some(quads), effect)
    }

    /// Hold the applied snapshot while a display owns the staged frame.
    /// Timers and deliveries can still run, even when a hidden window stops drawing.
    pub fn hold_presentation(&mut self) {
        self.awaiting_display = true;
        self.stale = false;
    }

    /// A guarded reset can retire a hidden frame that GTK will never paint.
    #[cfg(all(target_os = "linux", feature = "commands"))]
    pub(crate) fn revoke_presentation(&mut self) -> Result<(), String> {
        self.cancel_height()?;
        self.presented = None;
        self.editor = None;
        self.blur = None;
        self.scroll.clear();
        #[cfg(feature = "pointing")]
        self.across.clear();
        #[cfg(feature = "follow-end")]
        self.follow.clear();
        self.typed.clear();
        self.menus.dismiss(0);
        self.focus = None;
        // An applied revision may still be waiting for its first staging.
        // Refuse that revision too. Its controls refer to the previous visit.
        self.awaiting_display = false;
        if let Some(revision) = self.unshown.take() {
            if self.engine.refuse(self.acknowledgement(revision)) != Verdict::Accepted {
                return Err("Unable to retire the guarded window revision".into());
            }
        }
        self.settle()?;
        Ok(())
    }

    /// Borrow the applied revision and its current input and scroll state for painting.
    pub fn view(&self) -> View<'_> {
        let (focus, caret) = self.painted_focus();
        View {
            snapshot: &self.snapshot,
            companion: &self.companion,
            menus: Some(&self.menus),
            scroll: &self.scroll,
            #[cfg(feature = "pointing")]
            across: &self.across,
            focus,
            caret,
            typed: &self.typed,
            #[cfg(feature = "slider")]
            slider: self.slider_position(),
            pictures: &self.given,
            #[cfg(feature = "artwork")]
            artwork: self.artwork.as_deref(),
            #[cfg(feature = "dialogs")]
            actions: self.dialogs.actions,
            #[cfg(feature = "places")]
            places: self.places,
            size: self.size,
        }
    }

    /// `painted` has been handed to the display: input is aimed at it from now on. The
    /// revision it shows is acknowledged, and what the session changed while the frame
    /// was on its way is applied, for the next frame.
    pub fn present(&mut self, painted: Painted) -> Result<(), String> {
        self.present_recycling(painted).map(drop)
    }

    /// Present and give the caller the pixels of the frame this one replaced.
    pub fn present_recycling(&mut self, painted: Painted) -> Result<Vec<u32>, String> {
        #[cfg(feature = "follow-end")]
        if self.unshown.is_some() {
            self.observe_followers(&painted);
        }
        let mut previous = self.presented.replace(painted);
        self.presented.as_ref().unwrap().recycle(&mut previous);
        let held = std::mem::take(&mut self.awaiting_display);
        self.stale &= held;
        let revision = self.unshown.take();
        if let Some(revision) = revision {
            self.engine.acknowledge(self.acknowledgement(revision));
        }
        if held || revision.is_some() {
            self.settle()?;
        }
        Ok(previous.map(|old| old.frame.pixels).unwrap_or_default())
    }

    /// Paint and present in one step, where nothing is between the two: a test, or a
    /// frame written to a file.
    pub fn frame(&mut self) -> Result<&Frame, String> {
        let staged = self.stage();
        self.present(staged)?;
        Ok(&self
            .presented
            .as_ref()
            .expect("a frame was just presented")
            .frame)
    }
}

#[cfg(test)]
#[path = "stage_tests.rs"]
mod tests;
