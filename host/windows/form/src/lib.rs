//! A new mount starts with its Contract value. Retained controls keep
//! their live drafts across delayed frames and changes in reading order.
mod admit;
#[cfg(feature = "documents")]
mod document;
#[cfg(test)]
#[path = "../tests/edits/mod.rs"]
mod edits;
pub use admit::{AppPlan, FormPlan};
use display::{paint, Frame, Host, Painted, Rect};
#[cfg(feature = "note-search")]
pub use document::SelectedNote;
#[cfg(feature = "documents")]
pub use document::LIMIT as DOCUMENT_BYTES;
use exact_scene::{
    flag,
    text::{AxisOffer, Measurement, StyledPlatform, WhiteSpace},
    Font, Kind, Metrics,
};
use exact_windows_editor::{Edit, Field};
use std::sync::Arc;

pub use exact_windows::field::{Face, Keyboard};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ButtonId {
    pub session: u64,
    pub generation: u32,
    pub node: u32,
}

pub struct Button {
    pub id: ButtonId,
    pub index: usize,
    pub area: Rect,
    pub caption: String,
}

pub struct Label {
    pub area: Rect,
    /// Break lines at the width layout measured. `area` has snapped edges.
    pub width: u32,
    pub text: String,
    pub size: f32,
    pub weight: u16,
    pub wrap: bool,
    pub break_words: bool,
    pub color: u32,
}

#[cfg(windows)]
impl Label {
    pub fn style(&self) -> exact_windows::LabelStyle {
        use exact_scene::text::WhiteSpace::{Pre, PreWrap};
        exact_windows::LabelStyle {
            face: exact_windows::LabelFace {
                size: self.size,
                weight: self.weight,
                italic: false,
                family: 0,
                spacing: 0.,
                tabular: false,
                decoration: 0,
            },
            clamp: 0,
            balance: false,
            height: None,
            rtl: false,
            break_words: self.break_words,
            space: if self.wrap { PreWrap } else { Pre },
        }
    }
}

/// A button that the window lists in its menu bar instead of on the page.
#[cfg(feature = "apps")]
pub struct MenuItem {
    pub id: ButtonId,
    pub placement: String,
    pub title: String,
    /// The letter that runs the command together with Control.
    pub key: Option<u8>,
}

#[cfg(feature = "apps")]
pub type Menu = Arc<[MenuItem]>;

#[cfg(feature = "apps")]
struct Listed {
    menu: Menu,
    nodes: std::collections::BTreeSet<u32>,
}

pub struct Page {
    #[cfg(feature = "apps")]
    pub menu: Option<Menu>,
    pub painted: Painted,
    pub content_height: i32,
    pub fields: Vec<Face>,
    pub buttons: Vec<Button>,
    pub labels: Vec<Label>,
    pub revision: u64,
}

struct Mount {
    since: u64,
    field: Field,
    // End of the last accepted splice in UTF-16 units and UTF-8 bytes.
    // Admission guarantees that only this field writes its slot.
    cursor: (usize, usize),
    #[cfg(test)]
    visited: std::cell::Cell<usize>,
    accepted: u64,
    read_only: bool,
    secure: bool,
    multiline: bool,
    keyboard: Option<Keyboard>,
    initial: Arc<str>,
}

/// Only a `pre-wrap` label is painted as a paragraph. The others keep one line, so reserve one.
struct Lines<T>(T);

impl<T: StyledPlatform> StyledPlatform for Lines<T> {
    fn measure_field(&self, request: &Measurement<'_>) -> Metrics {
        self.0.measure_field(request)
    }

    fn measure(&self, request: &Measurement<'_>) -> Metrics {
        let mut paragraph = request.paragraph;
        if paragraph.white_space != WhiteSpace::PreWrap {
            paragraph.overflow_wrap = Default::default();
            // A row can still shrink the label to its longest word.
            if !matches!(request.width, AxisOffer::MinContent) {
                paragraph.white_space = WhiteSpace::Nowrap;
            }
        }
        self.0.measure(&Measurement {
            paragraph,
            ..*request
        })
    }
}

/// Take the controls from the paint walk, and each label in the content box it is painted in.
struct Faces<C, L>(C, L);

impl<C, L> paint::Native for Faces<C, L>
where
    C: FnMut(u32, Kind, Rect) -> bool,
    L: FnMut(paint::Label<'_>),
{
    fn delegate(&mut self, node: u32, kind: Kind, area: Rect) -> bool {
        (self.0)(node, kind, area)
    }

    fn label(
        &mut self,
        _: &paint::View<'_>,
        _: &mut Frame,
        label: paint::Label<'_>,
        _: &mut Option<&mut Vec<paint::Quad>>,
    ) -> bool {
        (self.1)(label);
        true
    }
}

type FormHost = Host<(), (), false, false, { cfg!(feature = "apps") }>;

pub struct Form {
    host: FormHost,
    #[cfg(feature = "documents")]
    document: Option<document::FileSession>,
    #[cfg(windows)]
    measure: exact_windows::LabelMeasurer,
    fields: Vec<Mount>,
    buttons: Vec<(ButtonId, usize, u64)>,
    #[cfg(feature = "apps")]
    listed: Option<Box<Listed>>,
    conditional: bool,
    mounted: Option<u64>,
    shown: Option<u64>,
    desired: ((u32, u32), f32),
    text_scale: f32,
}

impl FormPlan {
    pub fn open(self, size: (u32, u32)) -> Result<Form, String> {
        let url = self.url.as_deref().unwrap_or("/");
        let conditional = !self.plan.regions.is_empty();
        #[cfg(windows)]
        let measure = exact_windows::LabelMeasurer::new().map_err(|e| e.to_string())?;
        #[cfg(windows)]
        let labels = measure.clone();
        #[cfg(not(windows))]
        let labels = display::font::platform(&self.plan).map(|_| display::font::Measurer)?;
        let labels = Box::new(Lines(labels));
        let host = FormHost::boot_measured(self.plan, url, (), (), size, admit::LINKS, labels)?;
        // The engine has evaluated every root slot, even for fields in hidden branches.
        for name in self.computed_inputs {
            admit::check_input(host.root_string(&name).ok_or("expected a string state")?)?;
        }
        // Admission allows only literal placements, captions and shortcuts,
        // so the commands of the first frame stay right.
        #[cfg(feature = "apps")]
        let listed = self.menu.then(|| {
            let session = host.snapshot().header.session;
            let placed = host.commands(admit::shortcut).into_iter();
            let menu: Menu = placed
                .filter(|command| !command.placement.is_empty())
                .map(|command| MenuItem {
                    id: ButtonId {
                        session,
                        generation: command.generation,
                        node: command.node,
                    },
                    placement: command.placement,
                    title: command.title,
                    key: command.keys.first().copied(),
                })
                .collect();
            let nodes = menu.iter().map(|item| item.id.node).collect();
            Box::new(Listed { menu, nodes })
        });
        let mut form = Form {
            host,
            #[cfg(feature = "documents")]
            document: None,
            #[cfg(windows)]
            measure,
            fields: Vec::new(),
            buttons: Vec::new(),
            #[cfg(feature = "apps")]
            listed,
            conditional,
            mounted: None,
            shown: None,
            desired: (size, 1.),
            text_scale: 1.,
        };
        form.refresh()?;
        let listed = form.listed().count();
        if !conditional
            && (form.fields.len() != self.fields || form.buttons.len() + listed != self.buttons)
        {
            return Err("make every field and button visible at startup".into());
        }
        Ok(form)
    }
}

impl Form {
    /// The buttons that the window lists in its menu bar.
    fn listed(&self) -> impl Iterator<Item = ButtonId> + '_ {
        #[cfg(feature = "apps")]
        return self
            .listed
            .iter()
            .flat_map(|listed| listed.menu.iter().map(|item| item.id));
        #[cfg(not(feature = "apps"))]
        std::iter::empty()
    }

    /// Whether this button is in the menu bar and not on the page.
    fn in_menu(&self, _node: u32) -> bool {
        #[cfg(feature = "apps")]
        return self
            .listed
            .as_ref()
            .is_some_and(|listed| listed.nodes.contains(&_node));
        #[cfg(not(feature = "apps"))]
        false
    }

    fn refresh(&mut self) -> Result<(), String> {
        let host = &self.host;
        let snap = host.snapshot();
        let header = &snap.header;
        if self
            .mounted
            .is_some_and(|revision| !self.conditional || revision == header.revision)
        {
            return Ok(());
        }
        let mut fields = Vec::new();
        let mut buttons = Vec::new();
        for node in snap.reading_order() {
            let row = snap.item(node).unwrap().node;
            if Kind::of(row.kind) == Some(Kind::Button) && !self.in_menu(node) {
                let id = ButtonId {
                    session: header.session,
                    generation: row.generation,
                    node,
                };
                let since = self
                    .buttons
                    .iter()
                    .find(|b| b.0 == id)
                    .map_or(header.revision, |b| b.2);
                buttons.push((id, fields.len() + buttons.len(), since));
            }
            if Kind::of(row.kind) != Some(Kind::Field) {
                continue;
            }
            let field = Field {
                session: header.session,
                generation: row.generation.into(),
                node,
            };
            if let Some(i) = self.fields.iter().position(|old| old.field == field) {
                fields.push(self.fields.swap_remove(i));
                continue;
            }
            let meta = &host.companion().nodes[&node];
            let secure = meta.secure;
            let read_only = meta.preferences.as_ref().is_some_and(|p| p.read_only);
            let keyboard = meta
                .preferences
                .as_ref()
                .and_then(|prefs| prefs.input_mode.as_deref())
                .map(Keyboard::parse)
                .transpose()?;
            if secure && meta.placeholder.is_some() {
                return Err("omit the placeholder on password fields".into());
            }
            if secure && keyboard.is_some() {
                return Err("omit inputmode on password fields".into());
            }
            let multiline = row.flags & flag::FIELDMULTILINE != 0;
            let value = host.field_text(node);
            if row.flags & (flag::EDITABLE | flag::DISABLED) != flag::EDITABLE
                || (secure && (read_only || !value.is_empty() || multiline))
            {
                return Err("use enabled fields with valid initial text".into());
            }
            if !multiline {
                admit::check_input(value)?;
            }
            fields.push(Mount {
                cursor: (0, 0),
                #[cfg(test)]
                visited: Default::default(),
                field,
                since: header.revision,
                accepted: 0,
                read_only,
                secure,
                multiline,
                keyboard,
                initial: Arc::from(value),
            });
        }
        self.fields = fields;
        self.buttons = buttons;
        self.mounted = Some(header.revision);
        Ok(())
    }

    pub fn open(size: (u32, u32)) -> Result<Self, String> {
        FormPlan::profile()?.open(size)
    }

    pub fn resize(&mut self, size: (u32, u32)) -> Result<(), String> {
        self.resize_scaled(size, self.desired.1).map(|_| ())
    }

    pub fn set_dark(&mut self, dark: bool) {
        self.host.set_dark(dark);
    }

    pub fn resize_scaled(&mut self, size: (u32, u32), scale: f32) -> Result<bool, String> {
        if !(1.0..=2.25).contains(&scale) {
            return Err("unsupported Windows text size".into());
        }
        self.desired = (size, scale);
        // Each published scene still needs a frame at its original dimensions.
        if self.desired != (self.size(), self.text_scale) {
            if self.shown != Some(self.host.snapshot().header.revision) {
                return Ok(false);
            }
            self.host.resize_scaled(size, scale)?;
            self.text_scale = scale;
        }
        self.refresh()?;
        Ok(true)
    }

    pub fn scroll_root(&mut self, offset: u32) -> Result<(), String> {
        self.host.scroll_root(offset)?;
        self.refresh()
    }

    pub fn size(&self) -> (u32, u32) {
        self.host.size()
    }

    pub fn accepts_field(&self, field: Field, displayed: u64) -> bool {
        self.shown.is_some_and(|shown| displayed <= shown)
            && self
                .fields
                .iter()
                .any(|m| m.field == field && m.since <= displayed)
            && (!self.conditional
                || self.host.live_generation(field.node).map(u64::from) == Some(field.generation))
    }

    pub fn accepts_button(&self, id: ButtonId, displayed: u64) -> bool {
        self.shown.is_some_and(|shown| displayed <= shown)
            && (self
                .buttons
                .iter()
                .any(|&(button, _, since)| button == id && since <= displayed)
                || self.listed().any(|listed| listed == id))
            && (!self.conditional || self.host.live_generation(id.node) == Some(id.generation))
    }

    pub fn back(&mut self) -> Result<(), String> {
        if cfg!(feature = "apps") {
            self.host.key(display::Key::Back)?;
        }
        self.refresh()
    }

    pub fn press(&mut self, id: ButtonId, displayed: u64) -> Result<(), String> {
        if !self.accepts_button(id, displayed) {
            return Err("press requires a displayed button".into());
        }
        self.host.press(id.node)?;
        self.refresh()
    }

    pub fn submit(&mut self, field: Field, displayed: u64, revision: u64) -> Result<(), String> {
        if !self.accepts_field(field, displayed)
            || !self
                .fields
                .iter()
                .any(|m| m.field == field && !m.multiline && !m.secure && m.accepted == revision)
            || !self.host.companion().nodes[&field.node].has_submit
        {
            return Err("submit requires the current single-line draft".into());
        }
        self.host.submit(field.node)?;
        self.refresh()
    }

    pub fn edit(&mut self, edit: Edit) -> Result<(), String> {
        if !self.accepts_field(edit.field, edit.displayed) {
            return Err("unseen field edit".into());
        }
        let mount = self
            .fields
            .iter_mut()
            .find(|m| m.field == edit.field)
            .ok_or("wrong field mount")?;
        if mount.read_only {
            return Err("cannot edit a read-only field".into());
        }
        if edit.revision != mount.accepted + 1 {
            return Err("out of order field edit".into());
        }
        let draft = self.host.field_text(mount.field.node);
        #[cfg(test)]
        mount.visited.set(0);
        let (from, to) = (edit.replaced.start, edit.replaced.end);
        if from > to {
            return Err("reversed UTF-16 range".into());
        }
        // Anchor the second walk at the nearer of the last splice and
        // the start we just checked. Either walk can cross a surrogate.
        let byte_at = |target: usize, other| {
            let (units, byte) = [mount.cursor, other]
                .into_iter()
                .min_by_key(|&(at, _)| at.abs_diff(target))?;
            let (left, right) = draft.split_at_checked(byte)?;
            let back = units > target;
            let mut chars = if back { left } else { right }.chars();
            let mut distance = units.abs_diff(target);
            while distance > 0 {
                let ch = if back {
                    chars.next_back()
                } else {
                    chars.next()
                }?;
                distance = distance.checked_sub(ch.len_utf16())?;
                #[cfg(test)]
                mount.visited.set(mount.visited.get() + 1);
            }
            let rest = chars.as_str().len();
            Some(if back { rest } else { draft.len() - rest })
        };
        let start = byte_at(from, (0, 0)).ok_or("invalid UTF-16 start")?;
        let end = byte_at(to, (from, start)).ok_or("invalid UTF-16 end")?;
        let value = [&draft[..start], &edit.inserted, &draft[end..]].concat();
        self.host.enter(mount.field.node, value)?;
        mount.cursor = (
            from + edit.inserted.encode_utf16().count(),
            start + edit.inserted.len(),
        );
        mount.accepted = edit.revision;
        self.refresh()
    }

    pub fn stage(&self) -> Result<Page, String> {
        #[cfg(windows)]
        self.measure.check()?;
        let snap = self.host.snapshot();
        let mut fields = Vec::new();
        let mut labels = Vec::new();
        let mut buttons = Vec::new();
        let mut mounts = self.fields.iter();
        let controls = |node, kind, area| {
            match kind {
                Kind::Button if self.in_menu(node) => (),
                Kind::Button => buttons.push(Button {
                    id: ButtonId {
                        session: snap.header.session,
                        generation: snap.item(node).unwrap().node.generation,
                        node,
                    },
                    index: fields.len() + buttons.len(),
                    area,
                    caption: snap.name(node).unwrap_or_default(),
                }),
                Kind::Field => {
                    let mount = mounts.next();
                    let mut face = Face::project(
                        snap,
                        &self.host.companion().nodes[&node],
                        node,
                        area,
                        mount.map(|m| m.initial.clone()).unwrap_or_default(),
                        mount.and_then(|m| m.keyboard),
                    );
                    face.colors = self.host.dark_field_colors(node);
                    fields.push(face);
                }
                _ => return false,
            }
            true
        };
        let texts = |label: paint::Label<'_>| {
            let node = label.id;
            let size = snap.row::<Font>(node).map_or(16., |(f, _)| f.size);
            let palette = self.host.palette_at(node);
            let color = palette
                .text_ink(snap, node)
                .unwrap_or_else(|| palette.pick([0x000000ff, 0xffffffff]));
            // Only pre-wrap opts into paragraphs. Live summaries keep one line.
            let wrap = label.white_space == WhiteSpace::PreWrap;
            let weight = if wrap {
                let meta = self.host.companion().node(node);
                meta.and_then(|m| m.paragraph)
                    .map(|p| p.weight)
                    .filter(|w| *w != 0)
                    .unwrap_or(400)
            } else if size >= 18. {
                600
            } else {
                400
            };
            labels.push(Label {
                weight,
                wrap,
                break_words: wrap && label.break_words,
                area: label.rect,
                width: label.width,
                text: label.text.to_owned(),
                size,
                color,
            });
        };
        let mut faces = Faces(controls, texts);
        let painted = self
            .host
            .stage_native(Vec::new(), &mut faces, |_| Default::default());
        #[cfg(feature = "apps")]
        let painted = {
            let mut painted = painted;
            if let Some(listed) = &self.listed {
                let controls = &mut painted.controls;
                controls.retain(|control| !listed.nodes.contains(&control.node));
            }
            painted
        };
        if fields.len() != self.fields.len()
            || fields.iter().zip(&self.fields).any(|(f, m)| {
                f.field != m.field
                    || f.secure != m.secure
                    || f.read_only != m.read_only
                    || f.multiline != m.multiline
            })
        {
            return Err("the form changed its field mounts".into());
        }
        if buttons
            .iter()
            .map(|b| (b.id, b.index))
            .ne(self.buttons.iter().map(|&(id, index, _)| (id, index)))
            || buttons.iter().any(|b| b.caption.is_empty())
            || painted.controls.len() != fields.len() + buttons.len()
        {
            return Err("the form changed its controls".into());
        }
        let (width, height) = self.size();
        let window = Rect {
            x: 0,
            y: 0,
            w: width as i32,
            h: height as i32,
        };
        let (content_height, offset) = match painted.scrollers.as_slice() {
            [] => (window.h, 0),
            [root]
                if snap.roots() == [root.node]
                    && snap.window_frame(root.node)
                        == Some((0., 0., width as f32, height as f32))
                    && root.content.is_finite() =>
            {
                (
                    (root.content.round() as i32).max(window.h),
                    root.offset.round() as i32,
                )
            }
            _ => return Err("use one scroll area covering the window".into()),
        };
        for (i, control) in painted.controls.iter().enumerate() {
            let r = control.rect;
            let clipped = if content_height > window.h {
                control.clip != window
            } else {
                r.intersect(control.clip) != r
            };
            if r.w <= 20
                || r.h <= 16
                || r.x < 0
                || r.y < -offset
                || r.h > window.h
                || r.x.saturating_add(r.w) > window.w
                || r.y.saturating_add(r.h) > content_height - offset
                || clipped
                || painted.controls[..i]
                    .iter()
                    .any(|other| !other.rect.intersect(r).is_empty())
            {
                return Err(
                    "give each field and button room inside the window without overlap".into(),
                );
            }
        }
        Ok(Page {
            #[cfg(feature = "apps")]
            menu: self.listed.as_ref().map(|listed| listed.menu.clone()),
            content_height,
            painted,
            fields,
            buttons,
            labels,
            revision: snap.header.revision,
        })
    }

    /// Acknowledging this frame can release another revision immediately.
    /// Return true when the presenter owes the app another frame.
    pub fn present(&mut self, painted: Painted) -> Result<bool, String> {
        self.shown = Some(self.host.snapshot().header.revision);
        self.host.present(painted)?;
        self.resize(self.desired.0)?;
        Ok(self.host.stale())
    }
}
