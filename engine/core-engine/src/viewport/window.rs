use super::*;

// An AppKit safe rectangle can reach past the view. Only the part
// inside its bounds is unavailable to layout. Leave invalid data invalid.
pub(super) fn clearance(raw: SafeAreaInsets) -> SafeAreaInsets {
    insets(inset_edges(raw).map(|v| if v.is_finite() { v.max(0.) } else { v }))
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32> InsetViewport
    for CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    fn resize_with_window_insets(
        &mut self,
        viewport: Viewport,
        insets: SafeAreaInsets,
        mut window: exact_engine_api::WindowInsets,
    ) -> Verdict {
        let mut next = self.viewport_sample();
        next.width = viewport.width;
        next.height = viewport.height;
        next.font = viewport.font;
        next.safe_area = if cfg!(exact_host_appkit) || window.frames.is_some() {
            clearance(insets)
        } else {
            insets
        };
        if let Some(dark) = window.system_dark {
            next.preferences = (next.preferences & !16) | (u32::from(dark) << 4);
        }
        let gap = self.window.layout_env().keyboard_gap;
        // Keep the host values for hierarchy readers. Only layout uses page points.
        let frames = window.frames.take();
        let bands;
        let native = if let Some(frames) = &frames {
            let zoom = frames.page_zoom;
            if !zoom.is_finite() || zoom <= 0. {
                return Verdict::AppRefused;
            }
            bands = appkit_bands(frames, insets, window.content, window.screen);
            let native = NativeReport {
                auxiliary: (window.screen.is_some() && frames.reads_auxiliary)
                    .then_some(&frames.auxiliary),
                ..NativeReport::chain(&bands)
            };
            if !native.valid_appkit() {
                return Verdict::AppRefused;
            }
            if zoom != 1. {
                let logical =
                    |edges| super::insets(inset_edges(edges).map(|v| (f64::from(v) / zoom) as f32));
                next.safe_area = logical(next.safe_area);
                window.content = window.content.map(logical);
                window.screen = window.screen.map(logical);
            }
            Some(native)
        } else {
            None
        };
        self.resize_placed_at::<true>(next, gap, Some(window), native, false)
    }

    fn resize_with_insets(&mut self, viewport: Viewport, insets: SafeAreaInsets) -> Verdict {
        #[cfg(exact_host_appkit)]
        let insets = clearance(insets);
        // An exactViewport resource can read the edges without any linked inset style.
        if self.window.env.is_some() || self.window.points.is_some() {
            let mut next = self.viewport_sample();
            next.width = viewport.width;
            next.height = viewport.height;
            next.font = viewport.font;
            next.safe_area = insets;
            let gap = self.window.layout_env().keyboard_gap;
            return self.resize_placed_at::<true>(next, gap, None, None, false);
        }
        self.log.resize_refused = None;
        let Some(values) = LayoutEnv::edges_units(inset_edges(insets)) else {
            return Verdict::AppRefused;
        };
        self.resize_viewport::<true>(viewport, Some(values))
    }
}

impl WindowState {
    pub(crate) fn geometry(
        &self,
    ) -> (
        exact_core::layout_seam::LayoutEnv,
        Option<exact_core_plan::NativeSnapshot>,
        bool,
    ) {
        (
            self.layout_env(),
            self.env.as_deref().and_then(|e| e.chain.clone()),
            self.env.as_deref().is_some_and(|e| e.keyboard_reported),
        )
    }
}

pub(super) fn band(relation: u32, rect: SegmentRect, insets: Option<SafeAreaInsets>) -> NativeBand {
    NativeBand {
        relation,
        available: u32::from(insets.is_some()),
        frame: [rect.x, rect.y, rect.width, rect.height],
        insets: inset_edges(insets.unwrap_or_default()),
        ..Default::default()
    }
}

fn appkit_bands(
    frames: &WindowFrames,
    insets: SafeAreaInsets,
    content: Option<SafeAreaInsets>,
    screen: Option<SafeAreaInsets>,
) -> [NativeBand; 6] {
    let session = Some(insets);
    // The content view supplies its own raw safe area, independent of contentLayoutRect.
    let root = Some(frames.content_safe);
    [
        band(0, frames.session, session),
        band(2, frames.session, session),
        band(3, frames.content, root),
        band(4, frames.content, root),
        band(6, frames.content, content),
        band(7, frames.display, screen),
    ]
}
