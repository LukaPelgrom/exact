use super::*;

#[cfg(all(target_os = "linux", feature = "signed-live"))]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Request {
    Check,
    Activate,
}

#[cfg(all(target_os = "linux", feature = "signed-live"))]
impl Host {
    pub(crate) fn ready_for_update(&self) -> bool {
        self.asked.is_empty()
            && !self.posted
            && self.editor.is_none()
            && self.typing.is_none()
            && self.contact.is_none()
            && self.unshown.is_none()
            && !self.awaiting_display
            && self.menus.stack.is_empty()
            && self.engine.open_modals().is_empty()
            && self.engine.drain_terminal_live_tickets().is_empty()
    }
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
    pub(crate) fn start_measured(
        plan: impl exact_core_plan::IntoPlan,
        (session, url, configure): (
            u64,
            &str,
            impl FnOnce(&mut CoreEngine<DATA, EDITS, ROUTES, SELECT>),
        ),
        calls: C,
        http: H,
        size: (u32, u32),
        links: Links,
        platform: Box<dyn exact_scene::text::StyledPlatform>,
    ) -> Result<Self, String> {
        let plan = plan.into_plan();
        let inputs = HostInputs {
            viewport: viewport(size),
            platform,
            column: StyleColumn::Neutral,
        };
        #[cfg(all(target_os = "linux", feature = "desktop"))]
        let media = media_for(&plan);
        let mut engine = CoreEngine::product(plan, session, inputs, links.in_outlet::<DATA>())?;
        engine.set_drawn_bars(true);
        configure(&mut engine);
        #[cfg(feature = "sized-buttons")]
        engine.set_native_button_sizing(true);
        engine.open(url).map_err(|refusal| format!("{refusal:?}"))?;
        Ok(Self::mounted(
            engine,
            calls,
            http,
            size,
            #[cfg(all(target_os = "linux", feature = "desktop"))]
            media,
        ))
    }

    pub(crate) fn mounted(
        engine: CoreEngine<DATA, EDITS, ROUTES, SELECT>,
        calls: C,
        http: H,
        size: (u32, u32),
        #[cfg(all(target_os = "linux", feature = "desktop"))] media: Option<Box<Media>>,
    ) -> Self {
        Self {
            engine,
            #[cfg(all(target_os = "linux", feature = "signed-live"))]
            delivery: None,
            #[cfg(feature = "contrast")]
            contrast: None,
            #[cfg(feature = "toggles")]
            opened: None,
            #[cfg(feature = "place")]
            place: None,
            #[cfg(all(target_os = "linux", feature = "desktop", feature = "wall-clock"))]
            wall: None,
            #[cfg(all(target_os = "linux", feature = "activities"))]
            activities: None,
            calls,
            http,
            #[cfg(feature = "loopback")]
            loopback: None,
            #[cfg(feature = "copy-output")]
            copy: None,
            #[cfg(feature = "web-links")]
            browse: None,
            #[cfg(feature = "web-links")]
            scheme: None,
            #[cfg(feature = "text-export")]
            export: None,
            #[cfg(feature = "desktop-audio")]
            seek: None,
            mailbox: Arc::default(),
            #[cfg(feature = "paired-arrows")]
            defer_replies: false,
            asked: HashMap::new(),
            calls_asked: 0,
            size,
            snapshot: Snapshot::default(),
            navigation: Default::default(),
            dark: false,
            companion: TerminalCompanion::default(),
            sheet: None,
            menus: Default::default(),
            #[cfg(feature = "shortcut-menu")]
            shortcut: None,
            #[cfg(all(target_os = "linux", feature = "desktop"))]
            media,
            #[cfg(feature = "artwork")]
            artwork: None,
            unshown: None,
            awaiting_display: false,
            presented: None,
            focus: None,
            scroll: HashMap::new(),
            #[cfg(feature = "pointing")]
            across: HashMap::new(),
            #[cfg(feature = "pointing")]
            pointing: Default::default(),
            #[cfg(feature = "follow-end")]
            follow: Default::default(),
            typed: HashMap::new(),
            prevented: false,
            posted: false,
            aimed: Vec::new(),
            #[cfg(feature = "providers")]
            view_commands: Vec::new(),
            native_aim: None,
            #[cfg(feature = "range-text")]
            replacement: None,
            editor: None,
            blur: None,
            closed: false,
            stale: true,
            deliveries: 0,
            search: |direction, from, stops| nearest(direction, from, stops.iter().copied()),
            pictures: None,
            #[cfg(feature = "web-reads")]
            stills: false,
            sampling: Default::default(),
            given: HashMap::new(),
            keyboard: None,
            typing: None,
            leave: None,
            keys: Keys::Keyboard,
            modifiers: 0,
            ring: true,
            slop: TOUCH_SLOP,
            pressed: None,
            click_canceled: false,
            #[cfg(feature = "slider")]
            slider: None,
            #[cfg(feature = "places")]
            places: false,
            #[cfg(feature = "dialogs")]
            dialogs: Default::default(),
            contact: None,
        }
    }
}
