//! The window frame the application draws for itself: a title bar, a shadow and
//! the edges a pointer can resize from.
//!
//! Each part is a synchronized subsurface around the content, so the content
//! keeps its own opaque buffer and a resize moves every part in one commit.
use super::super::{
    art::{color, Shape},
    interaction::{Aim, Hit},
};
use super::*;
use exact_scene::ColourRole;
use gtk4::{
    cairo::{self, Context as Canvas, Format::ARgb32, ImageSurface},
    pango,
};
use wayland_client::protocol::{wl_subcompositor, wl_subsurface};
use wp_cursor_shape_device_v1::Shape as Shape_;
use xdg_toplevel::{ResizeEdge, State};

/// The height of a desktop title bar, in layout pixels.
pub(in crate::desktop::direct) const HEADER: i32 = 46;
/// How far the shadow reaches from a floating window.
const SHADOW: i32 = 24;
/// The part of the shadow that takes the pointer.
const GRIP: i32 = 10;
const CORNER: i32 = 24;
const RADIUS: f64 = 12.;
/// Travel that turns a press on the title bar into a move.
const DRAG: f32 = 5.;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(in crate::desktop::direct) struct Mode {
    active: bool,
    maximized: bool,
    /// An edge touches the screen or another window, so there is no shadow.
    docked: bool,
}

impl Mode {
    pub fn read(states: &[u8]) -> Self {
        let mut mode = Self::default();
        for word in states.as_chunks::<4>().0 {
            match State::try_from(u32::from_ne_bytes(*word)) {
                Ok(State::Activated) => mode.active = true,
                Ok(State::Maximized) => (mode.maximized, mode.docked) = (true, true),
                Ok(
                    State::Fullscreen
                    | State::TiledLeft
                    | State::TiledRight
                    | State::TiledTop
                    | State::TiledBottom,
                ) => mode.docked = true,
                _ => {}
            }
        }
        mode
    }

    fn margin(self) -> i32 {
        if self.docked {
            0
        } else {
            SHADOW
        }
    }
}

/// What the title bar offers besides the title.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(in crate::desktop::direct) enum Tool {
    Back,
    Minimize,
    Maximize,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Zone {
    Tool(Tool),
    Title,
    Edge(ResizeEdge, Shape_),
}

/// Everything the title bar's pixels depend on.
#[derive(Clone, PartialEq)]
struct Look {
    size: (i32, i32),
    scale: u32,
    mode: Mode,
    title: String,
    back: bool,
    ring: bool,
    hover: Option<Tool>,
    pressed: bool,
    palette: crate::paint::Palette,
}

struct Side {
    surface: wl_surface::WlSurface,
    position: wl_subsurface::WlSubsurface,
    view: Option<wp_viewport::WpViewport>,
    buffer: Option<wl_buffer::WlBuffer>,
}

pub(super) struct Chrome {
    /// The title bar with the shadow above it, then the left, right and bottom shadows.
    sides: [Side; 4],
    pub mode: Mode,
    shown: Option<Look>,
    over: Option<Zone>,
    held: Option<(Zone, f32, f32)>,
    /// What the pressed tool will do. Back names the visit it was pressed on.
    tool: Option<Hit>,
    clicked: Option<Instant>,
}

/// Which edge a point outside the content belongs to, and the pointer it shows.
fn edge(x: i32, y: i32, (w, h): (i32, i32)) -> Option<(ResizeEdge, Shape_)> {
    let (left, right) = (x < 0, x >= w);
    let (top, bottom) = (y < -HEADER, y >= h);
    let near = |a: bool, n: i32, end: i32| {
        // A corner takes a stretch of both edges beside it.
        (a && n < CORNER, a && n >= end - CORNER)
    };
    let (up, down) = near(left || right, y + HEADER, h + HEADER);
    let (before, after) = near(top || bottom, x, w);
    Some(
        match (left || before, right || after, top || up, bottom || down) {
            (true, _, true, _) => (ResizeEdge::TopLeft, Shape_::NwResize),
            (_, true, true, _) => (ResizeEdge::TopRight, Shape_::NeResize),
            (true, _, _, true) => (ResizeEdge::BottomLeft, Shape_::SwResize),
            (_, true, _, true) => (ResizeEdge::BottomRight, Shape_::SeResize),
            _ if left => (ResizeEdge::Left, Shape_::WResize),
            _ if right => (ResizeEdge::Right, Shape_::EResize),
            _ if top => (ResizeEdge::Top, Shape_::NResize),
            _ if bottom => (ResizeEdge::Bottom, Shape_::SResize),
            _ => return None,
        },
    )
}

// Darkness at a distance from the window, fading to nothing at the margin.
fn shade(x: f64, y: f64, (w, h): (f64, f64), active: bool) -> u8 {
    // The light comes from slightly above.
    let y = y - 2.;
    let past = |n: f64, end: f64| (RADIUS - n).max(n - (end - RADIUS)).max(0.);
    let away = past(x, w).hypot(past(y, h)) - RADIUS;
    let left = 1. - (away / (f64::from(SHADOW) - 3.)).clamp(0., 1.);
    let peak = if active { 72. } else { 44. };
    (peak * left * left * left) as u8
}

impl Chrome {
    pub fn new(
        subs: &wl_subcompositor::WlSubcompositor,
        shell: &Shell,
        views: Option<&wp_viewporter::WpViewporter>,
        parent: &wl_surface::WlSurface,
        handle: &QueueHandle<Surface>,
    ) -> Self {
        let sides = std::array::from_fn(|_| {
            let surface = shell.compositor.create_surface(handle, CursorRole);
            let position = subs.get_subsurface(&surface, parent, handle, ());
            Side {
                view: views.map(|v| v.get_viewport(&surface, handle, ())),
                position,
                surface,
                buffer: None,
            }
        });
        Self {
            sides,
            mode: Mode::default(),
            shown: None,
            over: None,
            held: None,
            tool: None,
            clicked: None,
        }
    }

    /// The part's corner in content coordinates.
    pub fn origin(&self, surface: &wl_surface::WlSurface) -> Option<(f32, f32)> {
        let i = self.sides.iter().position(|s| s.surface == *surface)?;
        let look = self.shown.as_ref()?;
        let (x, y) = part(i, look.size, look.mode.margin()).0;
        Some((x as f32, y as f32))
    }

    fn zone(&self, host: &Model, x: f32, y: f32) -> Option<Zone> {
        let size = (host.viewport.0 as i32, host.viewport.1 as i32);
        let (x, y) = (x.floor() as i32, y.floor() as i32);
        if x >= 0 && y >= 0 && x < size.0 && y < size.1 {
            return None;
        }
        if let Some((edge, shape)) = edge(x, y, size) {
            return Some(Zone::Edge(edge, shape));
        }
        let back = host.back_button().is_some();
        let hit = host
            .desk
            .buttons
            .place(size.0, back)
            .find(|(_, r)| r.inset([-6; 4]).contains(x, y));
        Some(hit.map_or(Zone::Title, |(tool, _)| Zone::Tool(tool)))
    }
}

/// A part's corner and size around content of `size`.
fn part(i: usize, (w, h): (i32, i32), m: i32) -> ((i32, i32), (i32, i32)) {
    match i {
        0 => ((-m, -HEADER - m), (w + 2 * m, HEADER + m)),
        1 => ((-m, 0), (m, h)),
        2 => ((w, 0), (m, h)),
        _ => ((-m, h), (w + 2 * m, m)),
    }
}

impl Look {
    fn paint(
        &self,
        i: usize,
        tools: &[(Tool, Rect)],
        face: &pango::FontDescription,
    ) -> Result<(Vec<u8>, (u32, u32)), String> {
        let failed = |e: cairo::Error| e.to_string();
        let scale = f64::from(self.scale) / f64::from(ONE);
        let (origin, size) = part(i, self.size, self.mode.margin());
        let device = |n: i32| (f64::from(n) * scale).ceil() as i32;
        let (w, h) = (device(size.0), device(size.1));
        let mut data = vec![0; (w * h * 4) as usize];
        if !self.mode.docked {
            let outer = (f64::from(self.size.0), f64::from(self.size.1 + HEADER));
            for (row, line) in data.chunks_exact_mut(w as usize * 4).enumerate() {
                let y = (row as f64 + 0.5) / scale + f64::from(origin.1 + HEADER);
                for (column, pixel) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let x = (column as f64 + 0.5) / scale + f64::from(origin.0);
                    let alpha = shade(x, y, outer, self.mode.active);
                    *pixel = (u32::from(alpha) << 24).to_ne_bytes();
                }
            }
        }
        if i != 0 {
            return Ok((data, (w as u32, h as u32)));
        }
        let mut image = ImageSurface::create_for_data(data, ARgb32, w, h, w * 4).map_err(failed)?;
        {
            let ctx = Canvas::new(&image).map_err(failed)?;
            ctx.scale(scale, scale);
            ctx.translate((-origin.0).into(), (-origin.1).into());
            self.bar(&ctx, tools, face)?;
        }
        image.flush();
        let data = image.data().map_err(|e| e.to_string())?.to_vec();
        Ok((data, (w as u32, h as u32)))
    }

    fn bar(
        &self,
        ctx: &Canvas,
        tools: &[(Tool, Rect)],
        face: &pango::FontDescription,
    ) -> Result<(), String> {
        let failed = |e: cairo::Error| e.to_string();
        let width = self.size.0;
        let canvas = self.palette.role(ColourRole::Canvas).unwrap_or(u32::MAX);
        let ink = self.palette.role(ColourRole::CanvasText).unwrap_or(255);
        let dim = if self.mode.active { 255 } else { 128 };
        let bar = Rect::new(0, -HEADER, width, HEADER);
        // The bottom corners continue into the content below.
        let tall = Rect::new(0, -HEADER, width, HEADER + RADIUS as i32);
        ctx.save().map_err(failed)?;
        Shape::square(bar).path(ctx);
        ctx.clip();
        let shape = Shape::round(tall, if self.mode.docked { 0. } else { RADIUS });
        shape.fill(ctx, canvas | 255);
        shape.fill(ctx, crate::frame::faded(ink, 10));
        Shape::square(Rect::new(0, -1, width, 1)).fill(ctx, crate::frame::faded(ink, 30));
        ctx.restore().map_err(failed)?;

        let context = pangocairo::functions::create_context(ctx);
        context.set_font_description(Some(face));
        let label = pango::Layout::new(&context);
        label.set_ellipsize(pango::EllipsizeMode::End);
        let caption = |text: &str, r: Rect, weight, ink| {
            let attrs = pango::AttrList::new();
            attrs.insert(pango::AttrInt::new_weight(weight));
            label.set_attributes(Some(&attrs));
            label.set_width(r.w.max(0).saturating_mul(pango::SCALE));
            label.set_alignment(pango::Alignment::Center);
            label.set_text(text);
            let (_, h) = label.pixel_size();
            color(ctx, ink);
            ctx.move_to(r.x.into(), f64::from(r.y + (r.h - h) / 2));
            pangocairo::functions::show_layout(ctx, &label);
        };
        // The title stays centered in the window while it fits.
        let (mut before, mut after) = (12, 12);
        for (_, r) in tools {
            if r.x < width / 2 {
                before = before.max(r.x + r.w + 12);
            } else {
                after = after.max(width - r.x + 12);
            }
        }
        let even = before.max(after);
        let title = if width - 2 * even > 120 {
            Rect::new(even, -HEADER, width - 2 * even, HEADER)
        } else {
            Rect::new(before, -HEADER, width - before - after, HEADER)
        };
        if title.w > 0 {
            caption(
                &self.title,
                title,
                pango::Weight::Bold,
                crate::frame::faded(ink, dim),
            );
        }
        for &(tool, r) in tools {
            let hot = self.hover == Some(tool);
            let tint = match (hot, self.pressed) {
                (true, true) => 77,
                (true, false) => 46,
                _ => 26,
            };
            let ink = crate::frame::faded(ink, dim);
            let shape = Shape::round(
                r,
                if tool == Tool::Back {
                    7.
                } else {
                    f64::from(r.w) / 2.
                },
            );
            shape.fill(ctx, crate::frame::faded(ink, tint));
            let (x, y) = (f64::from(r.x), f64::from(r.y));
            color(ctx, ink);
            ctx.set_line_width(1.5);
            match tool {
                Tool::Back => {
                    caption("Back", r, pango::Weight::Medium, ink);
                    if self.ring {
                        let accent = self.palette.role(ColourRole::AccentColor);
                        color(ctx, accent.unwrap_or(0x3182eaff));
                        ctx.set_line_width(2.);
                        shape.inset([1; 4]).path(ctx);
                    }
                }
                Tool::Minimize => {
                    ctx.move_to(x + 8., y + 15.25);
                    ctx.line_to(x + 16., y + 15.25);
                }
                Tool::Maximize if self.mode.maximized => {
                    ctx.rectangle(x + 8.75, y + 10.25, 5., 5.);
                    ctx.move_to(x + 10.75, y + 8.25);
                    ctx.line_to(x + 15.75, y + 8.25);
                    ctx.line_to(x + 15.75, y + 13.25);
                }
                Tool::Maximize => ctx.rectangle(x + 8.75, y + 8.75, 6.5, 6.5),
                Tool::Close => {
                    ctx.move_to(x + 8.5, y + 8.5);
                    ctx.line_to(x + 15.5, y + 15.5);
                    ctx.move_to(x + 15.5, y + 8.5);
                    ctx.line_to(x + 8.5, y + 15.5);
                }
            }
            ctx.stroke().map_err(failed)?;
        }
        ctx.status().map_err(failed)
    }
}

impl Surface {
    /// Bring the frame up to date with the page about to be committed, and
    /// report whether a commit is needed to show it.
    pub(super) fn frame(
        &mut self,
        host: &Model,
        handle: &QueueHandle<Self>,
    ) -> Result<bool, String> {
        let chrome = &self.output.chrome;
        let back = host.back_button();
        let hover = match chrome.over {
            Some(Zone::Tool(tool)) => Some(tool),
            _ => None,
        };
        let look = Look {
            size: (host.viewport.0 as i32, host.viewport.1 as i32),
            scale: host.scale,
            mode: chrome.mode,
            title: host.title().to_owned(),
            back: back.is_some(),
            ring: host.keyboard_focus && back.is_some() && host.focused == back,
            pressed: hover.is_some() && chrome.held.is_some(),
            hover,
            palette: host.frame.palette,
        };
        let old = chrome.shown.as_ref();
        if old == Some(&look) {
            return Ok(false);
        }
        let moved =
            old.is_none_or(|o| (o.size, o.scale, o.mode) != (look.size, look.scale, look.mode));
        if old.is_none_or(|o| o.title != look.title) {
            self.window.set_title(look.title.clone());
        }
        let tools: Vec<_> = host.desk.buttons.place(look.size.0, look.back).collect();
        let (w, h) = look.size;
        let count = if moved { 4 } else { 1 };
        let mut buffers = Vec::with_capacity(count);
        for i in 0..count {
            let ((x, y), size) = part(i, look.size, look.mode.margin());
            if size.0 == 0 || size.1 == 0 {
                buffers.push(None);
                continue;
            }
            let (pixels, device) = look.paint(i, &tools, &host.desk.face)?;
            let (mut file, [(buffer, _)]) = self.pool(device, wl_shm::Format::Argb8888, handle)?;
            std::io::Write::write_all(&mut file, &pixels)
                .map_err(|e| format!("the window frame could not be written: {e}"))?;
            buffers.push(Some((buffer, (x, y), size, device)));
        }
        let m = look.mode.margin();
        let g = GRIP.min(m);
        let grips = [
            Rect::new(m - g, m - g, w + 2 * g, HEADER + g),
            Rect::new(m - g, 0, g, h),
            Rect::new(0, 0, g, h),
            Rect::new(m - g, 0, w + 2 * g, g),
        ];
        let sides = self.output.chrome.sides.iter_mut();
        for ((side, next), grip) in sides.zip(buffers).zip(grips) {
            if let Some(old) = side.buffer.take() {
                old.destroy();
            }
            let Some((buffer, at, size, device)) = next else {
                side.surface.attach(None, 0, 0);
                side.surface.commit();
                continue;
            };
            side.position.set_position(at.0, at.1);
            if let Some(view) = &side.view {
                view.set_destination(size.0, size.1);
            } else {
                side.surface.set_buffer_scale((host.scale / ONE) as i32);
            }
            if moved {
                let region = self.shell.compositor.create_region(handle, ());
                region.add(grip.x, grip.y, grip.w, grip.h);
                side.surface.set_input_region(Some(&region));
                region.destroy();
            }
            side.surface.attach(Some(&buffer), 0, 0);
            side.surface
                .damage_buffer(0, 0, device.0 as i32, device.1 as i32);
            side.surface.commit();
            side.buffer = Some(buffer);
        }
        if moved {
            self.role.set_window_geometry(0, -HEADER, w, h + HEADER);
        }
        self.output.chrome.shown = Some(look);
        Ok(true)
    }

    /// Handle the pointer over the frame. The content sees only what is not consumed.
    pub(super) fn frame_moved(&mut self, host: &Model, x: f32, y: f32) -> bool {
        let chrome = &mut self.output.chrome;
        if let Some((zone, from_x, from_y)) = chrome.held {
            let far = (x - from_x).abs().max((y - from_y).abs()) > DRAG;
            if zone == Zone::Title && far {
                chrome.held = None;
                if let Some(seat) = &self.output.seat {
                    self.window._move(seat, self.pressed);
                }
            }
            return true;
        }
        let zone = chrome.zone(host, x, y);
        chrome.over = zone;
        let shape = match zone {
            Some(Zone::Edge(_, shape)) if !chrome.mode.docked => shape,
            Some(_) => Shape_::Default,
            None => match host.aims(x, y) {
                Aim::Text => Shape_::Text,
                Aim::Link => Shape_::Pointer,
                Aim::Other => Shape_::Default,
            },
        };
        self.shape(shape);
        zone.is_some()
    }

    pub(super) fn frame_pressed(&mut self, host: &Model, x: f32, y: f32) -> bool {
        let serial = self.pressed;
        let chrome = &mut self.output.chrome;
        let Some(zone) = chrome.zone(host, x, y) else {
            return false;
        };
        let seat = self.output.seat.as_ref();
        match (zone, seat) {
            (Zone::Edge(edge, _), Some(seat)) if !chrome.mode.docked => {
                self.window.resize(seat, serial, edge);
            }
            (Zone::Title, _) => {
                let twice = chrome
                    .clicked
                    .take()
                    .is_some_and(|t| t.elapsed().as_millis() < 400);
                if twice {
                    self.toggle_maximized();
                } else {
                    chrome.clicked = Some(Instant::now());
                    chrome.held = Some((zone, x, y));
                }
            }
            (Zone::Tool(tool), _) => {
                chrome.tool = match tool {
                    Tool::Back => host.back_button(),
                    tool => Some(Hit::Tool(tool)),
                };
                chrome.over = Some(zone);
                chrome.held = Some((zone, x, y));
            }
            _ => {}
        }
        true
    }

    /// End a press that began on the frame.
    pub(super) fn frame_released(&mut self, host: &mut Model, x: f32, y: f32) -> bool {
        let chrome = &mut self.output.chrome;
        let Some((zone, ..)) = chrome.held.take() else {
            return false;
        };
        chrome.over = chrome.zone(host, x, y);
        let tool = chrome.tool.take();
        if let Some(hit) = tool.filter(|_| chrome.over == Some(zone)) {
            host.activate(hit);
        }
        true
    }

    pub(super) fn use_tool(&mut self, tool: Tool) {
        match tool {
            Tool::Minimize => self.window.set_minimized(),
            Tool::Maximize => self.toggle_maximized(),
            Tool::Close => self.closed = true,
            Tool::Back => {}
        }
    }

    pub(super) fn frame_left(&mut self) {
        let chrome = &mut self.output.chrome;
        (chrome.over, chrome.held, chrome.tool) = (None, None, None);
    }

    pub(super) fn frame_menu(&mut self, host: &Model, x: f32, y: f32) {
        let zone = self.output.chrome.zone(host, x, y);
        if let (Some(Zone::Title), Some(seat)) = (zone, &self.output.seat) {
            let at = (x as i32, y as i32 + HEADER);
            self.window.show_window_menu(seat, self.pressed, at.0, at.1);
        }
    }

    fn toggle_maximized(&mut self) {
        if self.output.chrome.mode.maximized {
            self.window.unset_maximized();
        } else {
            self.window.set_maximized();
        }
    }
}

/// The desktop's arrangement of window buttons.
#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::desktop::direct) struct Buttons {
    left: Vec<Tool>,
    right: Vec<Tool>,
}

impl Buttons {
    /// Read `left:right` lists of names, as desktops store them.
    pub fn read(layout: &str) -> Self {
        let side = |names: &str| {
            names
                .split(',')
                .filter_map(|name| match name.trim() {
                    "minimize" => Some(Tool::Minimize),
                    "maximize" => Some(Tool::Maximize),
                    "close" => Some(Tool::Close),
                    _ => None,
                })
                .collect()
        };
        let (left, right) = layout.split_once(':').unwrap_or(("", layout));
        Self {
            left: side(left),
            right: side(right),
        }
    }

    /// Where each tool sits, in content coordinates.
    pub fn place(&self, width: i32, back: bool) -> impl Iterator<Item = (Tool, Rect)> {
        const SIZE: i32 = 24;
        const STEP: i32 = 37;
        let y = -HEADER + (HEADER - SIZE) / 2;
        let mut placed = Vec::with_capacity(4);
        for (i, &tool) in self.left.iter().enumerate() {
            placed.push((tool, Rect::new(12 + i as i32 * STEP, y, SIZE, SIZE)));
        }
        for (i, &tool) in self.right.iter().rev().enumerate() {
            let x = width - 12 - SIZE - i as i32 * STEP;
            placed.push((tool, Rect::new(x, y, SIZE, SIZE)));
        }
        if back {
            let x = self.left.len() as i32 * STEP + 6;
            placed.push((Tool::Back, Rect::new(x, -HEADER + 6, 60, HEADER - 12)));
        }
        placed.into_iter()
    }
}

delegate_noop!(Surface: ignore wl_subcompositor::WlSubcompositor);
delegate_noop!(Surface: ignore wl_subsurface::WlSubsurface);
delegate_noop!(Surface: ignore wayland_client::protocol::wl_region::WlRegion);

#[cfg(test)]
#[path = "chrome_tests.rs"]
mod tests;
