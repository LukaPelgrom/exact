//! DirectWrite layout for software and device painting (LLP 1197 D3–D4).
#[cfg(feature = "quads")]
pub mod hardware;
#[cfg(exact_markdown_labels)]
mod markdown;
mod runs;
pub use runs::Face;
use runs::Runs;

use display::{
    font::ParagraphFacts,
    frame::{inner, Clip, Grid, Radii},
    paint::{finish, Label, Native, Palette, Quad, View},
    Frame, Rect,
};
use exact_scene::{
    text::{AxisOffer, Measurement, StyledPlatform, WhiteSpace},
    Metrics, Text, TextStyle,
};
use std::{
    cell::Cell,
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
};
use windows::{
    core::{w, Result, HRESULT},
    Win32::{
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Imaging::*,
        },
        System::Com::*,
    },
};
use windows_numerics::{Matrix3x2, Vector2};

#[derive(Clone)]
pub struct Measurer {
    factory: IDWriteFactory,
    failure: Rc<Cell<Option<HRESULT>>>,
}

#[derive(Clone, Copy, PartialEq)]
pub struct Style {
    pub face: Face,
    pub rtl: bool,
    pub space: WhiteSpace,
    pub break_words: bool,
    /// The most lines to show, or zero for all of them.
    pub clamp: u32,
    pub balance: bool,
    pub height: Option<f32>,
}

impl Style {
    fn wraps(&self) -> bool {
        !matches!(self.space, WhiteSpace::Pre | WhiteSpace::Nowrap)
    }

    pub fn format(&self, factory: &IDWriteFactory) -> Result<IDWriteTextFormat> {
        unsafe {
            let format = factory.CreateTextFormat(
                self.face.family(),
                None,
                DWRITE_FONT_WEIGHT(self.face.weight.into()),
                self.face.slant(),
                DWRITE_FONT_STRETCH_NORMAL,
                self.face.size.max(0.01),
                w!(""),
            )?;
            if self.rtl {
                format.SetReadingDirection(DWRITE_READING_DIRECTION_RIGHT_TO_LEFT)?;
            }
            format.SetWordWrapping(match self.wraps() {
                false => DWRITE_WORD_WRAPPING_NO_WRAP,
                true if self.break_words => DWRITE_WORD_WRAPPING_EMERGENCY_BREAK,
                true => DWRITE_WORD_WRAPPING_WHOLE_WORD,
            })?;
            Ok(format)
        }
    }
}

impl Measurer {
    pub fn new() -> Result<Self> {
        Ok(Self {
            factory: unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? },
            failure: Rc::default(),
        })
    }

    pub fn check(&self) -> std::result::Result<(), String> {
        match self.failure.get() {
            Some(code) => Err(format!("Windows label failed: {code:?}")),
            None => Ok(()),
        }
    }

    /// Lay out a paragraph as both measurement and painting see it.
    fn layout(
        &self,
        runs: &Runs,
        style: &Style,
        (width, height): (f32, f32),
    ) -> Result<(IDWriteTextLayout, Metrics)> {
        let factory = &self.factory;
        let layout = unsafe {
            let format = style.format(factory)?;
            factory.CreateTextLayout(&runs.chars, &format, width.max(1.), height.max(1.))?
        };
        runs.apply(factory, &layout, &style.face)?;
        let mut metrics = space_lines(&layout, style.height)?;
        if style.balance && style.wraps() {
            runs::balance(&layout)?;
        }
        if style.clamp > 0 && style.wraps() {
            metrics.height = runs::clamp(factory, &layout, style.clamp)?.ceil();
        }
        Ok((layout, metrics))
    }

    fn metrics(&self, request: &Measurement<'_>) -> Result<Metrics> {
        let paragraph = request.paragraph;
        let (_, break_words) = ParagraphFacts::measurement(request);
        let runs = Runs::measured(request);
        #[cfg(exact_markdown_labels)]
        let lead = paragraph.strut;
        #[cfg(not(exact_markdown_labels))]
        let lead = request.runs.first().map_or(paragraph.strut, |r| r.style);
        let style = Style {
            face: Face::styled(&lead),
            rtl: paragraph.direction as u8 != 0,
            space: paragraph.white_space,
            break_words,
            clamp: paragraph.line_clamp,
            balance: paragraph.text_wrap_style as u8 != 0
                && matches!(request.width, AxisOffer::Definite(_)),
            height: lead.line_height,
        };
        let width = match request.width {
            AxisOffer::MinContent => 1.,
            AxisOffer::MaxContent => 16_777_216.,
            AxisOffer::Definite(width) => width.round(),
        };
        Ok(self.layout(&runs, &style, (width, 16_777_216.))?.1)
    }
}

/// The height and baseline of a field's line. They depend only on the font, so
/// the text stays in place as other scripts are typed, and the painter and the
/// editor agree.
pub(crate) fn line_box(
    factory: &IDWriteFactory,
    face: &Face,
    height: Option<f32>,
) -> Result<(f32, f32)> {
    let style = Style {
        face: *face,
        rtl: false,
        space: WhiteSpace::Pre,
        clamp: 0,
        balance: false,
        break_words: false,
        height,
    };
    let mut lines = [DWRITE_LINE_METRICS::default()];
    unsafe {
        let format = style.format(factory)?;
        let layout = factory.CreateTextLayout(&[u16::from(b'x')], &format, 1e6, 1e6)?;
        layout.GetLineMetrics(Some(&mut lines), &mut 0)?;
    }
    let natural = lines[0].height;
    let height = height.unwrap_or(natural);
    Ok((height, lines[0].baseline + (height - natural) / 2.))
}

// Split extra leading equally above and below the natural line.
fn space_lines(layout: &IDWriteTextLayout, height: Option<f32>) -> Result<Metrics> {
    let mut m = DWRITE_TEXT_METRICS::default();
    unsafe {
        layout.GetMetrics(&mut m)?;
        let mut lines = vec![DWRITE_LINE_METRICS::default(); m.lineCount as usize];
        layout.GetLineMetrics(Some(&mut lines), &mut m.lineCount)?;
        let line = lines.first().copied().unwrap_or_default();
        let mut baseline = line.baseline;
        if let Some(h) = height {
            baseline += (h - line.height) / 2.;
            layout.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, h, baseline)?;
            layout.GetMetrics(&mut m)?;
        }
        Ok(Metrics::new(m.width.ceil(), m.height.ceil(), baseline))
    }
}

impl StyledPlatform for Measurer {
    fn measure(&self, request: &Measurement<'_>) -> Metrics {
        self.metrics(request).unwrap_or_else(|e| {
            // Measurement is infallible. Refuse the entire frame before publication.
            self.failure.set(Some(e.code()));
            Metrics::new(0., 0., 0.)
        })
    }
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

// Bound scratch space even for a paragraph much larger than the viewport.
const TILE_WIDTH: i32 = 1024;
const TILE_HEIGHT: i32 = 64;
/// A page keeps more layouts than it shows while it scrolls.
const LAYOUTS: usize = 512;
type Shape = (Style, i32, i32, bool, u32, bool);

/// One label's layout, and the last frame that drew it.
struct Laid {
    text: Box<str>,
    shape: Shape,
    layout: IDWriteTextLayout,
    frame: u64,
}

fn hash(text: &str, (style, w, h, single, alignment, ellipsis): &Shape) -> u64 {
    let mut hasher = DefaultHasher::new();
    let face = &style.face;
    let real = [face.size, face.spacing, style.height.unwrap_or(-1.)].map(f32::to_bits);
    let words = (
        style.space as u8,
        style.clamp,
        style.balance,
        style.break_words,
        style.rtl,
    );
    let drawn = (
        face.weight,
        face.italic,
        face.family,
        face.tabular,
        face.decoration,
    );
    (text, real, words, drawn, w, h, single, alignment, ellipsis).hash(&mut hasher);
    hasher.finish()
}

/// Per-window DirectWrite metrics and drawing on the window's STA thread.
pub struct Labels {
    /// Map layout units to the client pixels of the next frame.
    pub grid: Grid,
    pub(super) shown: Grid,
    measure: Measurer,
    layouts: HashMap<u64, Laid>,
    frame: u64,
    software: Option<Software>,
    pub(super) pending: Vec<Ink>,
    _apartment: Apartment,
}

impl Labels {
    pub fn new() -> Result<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            let apartment = Apartment;
            Ok(Self {
                grid: Grid::ONE,
                shown: Grid::ONE,
                measure: Measurer::new()?,
                layouts: HashMap::new(),
                frame: 0,
                software: None,
                pending: Vec::new(),
                _apartment: apartment,
            })
        }
    }

    /// Start a frame. Forget what neither of the last two frames drew, once
    /// there are many layouts.
    pub(super) fn begin(&mut self, grid: Grid) {
        self.grid = grid;
        self.frame += 1;
        if self.layouts.len() > LAYOUTS {
            let recent = self.frame - 2;
            self.layouts.retain(|_, laid| laid.frame >= recent);
        }
    }

    /// Use these metrics when creating the engine for this window.
    pub fn platform(&self) -> Box<dyn StyledPlatform> {
        Box::new(self.measure.clone())
    }

    /// Check both measurement and drawing before presenting the frame.
    pub fn check(&self) -> std::result::Result<(), String> {
        self.measure.check()
    }

    /// `nested` holds the runs of a paragraph whose texts are its children.
    fn prepare(
        &mut self,
        view: &View<'_>,
        frame: &Frame,
        label: Label<'_>,
        nested: Option<Runs>,
    ) -> Result<Option<Ink>> {
        let clip = self.grid.clip(label.clip).within(frame.bounds());
        let blank = match &nested {
            Some(runs) => runs.chars.is_empty(),
            None => label.text.is_empty(),
        };
        if clip.rect.is_empty() || blank || label.ink & 255 == 0 {
            return Ok(None);
        }
        let snapshot = view.snapshot;
        let own = match snapshot.item(label.id) {
            // A button's caption can follow a symbol.
            Some(item) if label.button => caption(view, item.children.as_slice()),
            _ => None,
        };
        let id = own.unwrap_or(label.id);
        let meta = view.companion.node(id);
        let facts = meta.and_then(|m| m.paragraph).unwrap_or_default();
        let face = match &nested {
            Some(runs) => runs.spans[0].face,
            None => Face::of(view, id),
        };
        // Only a paragraph follows these. A caption stays on its one line.
        let body = !label.button && !label.field(view);
        let style = Style {
            face,
            rtl: facts.rtl.unwrap_or(false),
            space: label.white_space,
            break_words: label.break_words,
            clamp: if body { facts.clamp } else { 0 },
            balance: body && facts.balance,
            height: facts.line_height,
        };
        #[cfg(exact_markdown_labels)]
        let wire = snapshot
            .row::<exact_scene::MarkdownRuns>(id)
            .map(|r| r.1.as_str());
        let rect = Rect {
            w: label.width as i32,
            ..label.rect
        };
        let alignment = if label.button {
            2
        } else if label.field(view) {
            // An input does not inherit an alignment, and its editor has none.
            0
        } else {
            snapshot.row::<TextStyle>(id).map_or(0, |s| s.0.alignment)
        };
        let ellipsis = meta.is_some_and(|m| m.text_overflow == 1) && !style.wraps();
        let key = (style, rect.w, rect.h, !body, alignment, ellipsis);
        // The same layout may still be in a displayed text layer. Set its
        // alignments only on a miss. Every paint recomputes origin and clip.
        let place = hash(label.text, &key);
        let frame = self.frame;
        let cached = self.layouts.get_mut(&place).filter(|laid| {
            nested.is_none() && laid.shape == key && laid.text.as_ref() == label.text
        });
        #[cfg(exact_markdown_labels)]
        let cached = cached.filter(|_| wire.is_none());
        let mut inks = Vec::new();
        let layout = if let Some(laid) = cached {
            laid.frame = frame;
            laid.layout.clone()
        } else {
            let cacheable = nested.is_none() && label.text.len() <= 256;
            let runs = nested.unwrap_or_else(|| {
                let mut runs = Runs::default();
                runs.push(label.text, style.space, face, None);
                runs.finish(style.space)
            });
            let size = (rect.w as f32, rect.h as f32);
            let (layout, _) = self.measure.layout(&runs, &style, size)?;
            #[cfg(exact_markdown_labels)]
            if let Some(wire) = wire.filter(|_| style.space.preserves()) {
                markdown::paint(&layout, style.face, label.text, wire)?;
                space_lines(&layout, style.height)?;
            }
            unsafe {
                if alignment == 2 {
                    layout.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                } else if matches!(alignment, 1 | 3) && (alignment == 3) != style.rtl {
                    layout.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
                }
                if label.field(view) {
                    let factory = &self.measure.factory;
                    let (height, baseline) = line_box(factory, &face, style.height)?;
                    let uniform = DWRITE_LINE_SPACING_METHOD_UNIFORM;
                    layout.SetLineSpacing(uniform, height, baseline)?;
                }
                if !body {
                    layout.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                }
                if ellipsis {
                    runs::ellipsis(&self.measure.factory, &layout)?;
                }
            }
            inks.extend(runs.spans.iter().filter_map(|s| Some((s.range, s.ink?))));
            #[cfg(exact_markdown_labels)]
            let cacheable = cacheable && wire.is_none();
            if cacheable {
                let laid = Laid {
                    text: label.text.into(),
                    shape: key,
                    layout: layout.clone(),
                    frame,
                };
                self.layouts.insert(place, laid);
            }
            layout
        };
        // A balanced paragraph is narrower than its box. Place it as its lines align.
        let spare = if style.balance {
            rect.w as f32 - unsafe { layout.GetMaxWidth() }
        } else {
            0.
        };
        let shift = match alignment {
            2 => spare / 2.,
            3 => spare,
            0 if style.rtl => spare,
            _ => 0.,
        };
        unsafe {
            let edges = layout.GetOverhangMetrics()?;
            let (sx, sy) = self.grid.scale();
            let rect = self.grid.rect(rect);
            let edge = |v: f32| -(v.ceil() as i32) - 2;
            let ink = rect
                .inset([
                    edge(edges.top * sy),
                    edge((edges.right - spare) * sx),
                    edge(edges.bottom * sy),
                    edge(edges.left * sx),
                ])
                .intersect(clip.rect);
            if ink.is_empty() {
                return Ok(None);
            }
            Ok(Some(Ink {
                layout,
                transform: Matrix3x2::scale(sx, sy)
                    * Matrix3x2::translation(rect.x as f32 + shift * sx, rect.y as f32),
                inks,
                color: color(label.ink | 255),
                opacity: label.ink & 255,
                clip,
                bounds: ink,
                at: 0,
            }))
        }
    }

    fn paint(&mut self, frame: &mut Frame, ink: &Ink) -> Result<()> {
        if self.software.is_none() {
            self.software = Some(Software::new()?);
        }
        self.software.as_mut().unwrap().paint(frame, ink)
    }

    fn draw(
        &mut self,
        view: &View<'_>,
        frame: &mut Frame,
        label: Label<'_>,
        nested: Option<Runs>,
        batch: &mut Option<&mut Vec<Quad>>,
    ) -> Result<()> {
        let Some(mut ink) = self.prepare(view, frame, label, nested)? else {
            return Ok(());
        };
        if ink.clip.round.is_some() || ink.opacity != 255 || self.pending.len() == 4096 {
            finish::<true>(frame, batch, self);
        }
        if let Some(quads) = batch {
            ink.at = quads.len();
            self.pending.push(ink);
            Ok(())
        } else {
            self.paint(frame, &ink)
        }
    }
}

pub(super) struct Ink {
    layout: IDWriteTextLayout,
    transform: Matrix3x2,
    /// Runs with their own ink. The label's ink covers the rest.
    inks: Vec<(DWRITE_TEXT_RANGE, u32)>,
    color: D2D1_COLOR_F,
    opacity: u32,
    clip: Clip,
    bounds: Rect,
    at: usize,
}

impl Ink {
    /// Give each run its brush. A brush belongs to the target that draws it.
    fn dye(&self, target: &ID2D1RenderTarget) -> Result<()> {
        for &(range, ink) in &self.inks {
            unsafe {
                let brush = target.CreateSolidColorBrush(&color(ink), None)?;
                self.layout.SetDrawingEffect(&brush, range)?;
            }
        }
        Ok(())
    }

    fn draw(&self, target: &ID2D1RenderTarget, brush: &ID2D1SolidColorBrush, x: i32, y: i32) {
        // Translate a tile without changing the logical line breaks.
        unsafe {
            target.SetTransform(&Matrix3x2 {
                M31: self.transform.M31 - x as f32,
                M32: self.transform.M32 - y as f32,
                ..self.transform
            });
            brush.SetColor(&self.color);
            target.DrawTextLayout(
                Vector2::default(),
                &self.layout,
                brush,
                D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
            );
        }
    }
}

fn color(rgba: u32) -> D2D1_COLOR_F {
    let [r, g, b, a] = rgba.to_be_bytes().map(|v| f32::from(v) / 255.);
    D2D1_COLOR_F { r, g, b, a }
}

const PREMULTIPLIED_BGRA: D2D1_PIXEL_FORMAT = D2D1_PIXEL_FORMAT {
    format: DXGI_FORMAT_B8G8R8A8_UNORM,
    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
};

struct Software {
    target: ID2D1RenderTarget,
    bitmap: IWICBitmap,
    brush: ID2D1SolidColorBrush,
}

impl Software {
    fn new() -> Result<Self> {
        unsafe {
            let wic: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let bitmap = wic.CreateBitmap(
                TILE_WIDTH as u32,
                TILE_HEIGHT as u32,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapCacheOnLoad,
            )?;
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let target = d2d.CreateWicBitmapRenderTarget(
                &bitmap,
                &D2D1_RENDER_TARGET_PROPERTIES {
                    r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                    pixelFormat: PREMULTIPLIED_BGRA,
                    dpiX: 96.,
                    dpiY: 96.,
                    ..Default::default()
                },
            )?;
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            Ok(Self {
                brush: target.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?,
                target,
                bitmap,
            })
        }
    }

    fn paint(&mut self, frame: &mut Frame, label: &Ink) -> Result<()> {
        let ink = label.bounds;
        label.dye(&self.target)?;
        unsafe {
            for y in (ink.y..ink.y + ink.h).step_by(TILE_HEIGHT as usize) {
                // A changing clip must not shift the subpixel origin of a glyph.
                let first = ink.x / TILE_WIDTH * TILE_WIDTH;
                for origin in (first..ink.x + ink.w).step_by(TILE_WIDTH as usize) {
                    let x = origin.max(ink.x);
                    let w = (ink.x + ink.w).min(origin + TILE_WIDTH) - x;
                    let h = (ink.y + ink.h - y).min(TILE_HEIGHT);
                    let left = x - origin;
                    let part = D2D_RECT_F {
                        left: left as f32,
                        top: 0.,
                        right: (left + w) as f32,
                        bottom: h as f32,
                    };
                    self.target.BeginDraw();
                    self.target.SetTransform(&Matrix3x2::identity());
                    self.target
                        .PushAxisAlignedClip(&part, D2D1_ANTIALIAS_MODE_ALIASED);
                    self.target.Clear(None);
                    label.draw(&self.target, &self.brush, origin, y);
                    self.target.PopAxisAlignedClip();
                    self.target.EndDraw(None, None)?;
                    let area = WICRect {
                        X: left,
                        Y: 0,
                        Width: w,
                        Height: h,
                    };
                    // The drawing stays locked until this tile is blended.
                    let lock = self.bitmap.Lock(&area, WICBitmapLockRead.0 as u32)?;
                    let stride = lock.GetStride()? as usize;
                    let (mut size, mut data) = (0, std::ptr::null_mut());
                    lock.GetDataPointer(&mut size, &mut data)?;
                    // SAFETY: the lock owns this many readable bytes until it drops.
                    let pixels = std::slice::from_raw_parts(data, size as usize);
                    for dy in 0..h {
                        let (a, b) = label.clip.columns(y + dy, x, x + w);
                        for col in a..b {
                            let pixel = &mut frame.pixels
                                [(y + dy) as usize * frame.width as usize + col as usize];
                            let start = dy as usize * stride + (col - x) as usize * 4;
                            blend(pixel, &pixels[start..start + 4], label.opacity);
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

fn blend(pixel: &mut u32, bgra: &[u8], opacity: u32) {
    let alpha = u32::from(bgra[3]) * opacity;
    if alpha == 0 {
        return;
    }
    let channel = |i: usize| {
        let shift = i * 8;
        let sum = u32::from(bgra[i]) * opacity * 255 + (*pixel >> shift & 255) * (65025 - alpha);
        ((sum + 32512) / 65025).min(255) << shift
    };
    *pixel = channel(3) | channel(2) | channel(1) | channel(0);
}

/// A dialog's title, in the size and weight that Windows gives its own.
#[cfg(feature = "shell")]
fn heading(view: &View<'_>, id: u32, text: &str) -> (Runs, Style) {
    let style = Style {
        face: Face {
            size: 20.,
            weight: 600,
            ..Face::of(view, id)
        },
        rtl: false,
        space: WhiteSpace::Normal,
        clamp: 0,
        balance: false,
        break_words: false,
        height: None,
    };
    let mut runs = Runs::default();
    runs.push(text, style.space, style.face, None);
    (runs.finish(style.space), style)
}

/// The one text among a button's children.
fn caption(view: &View<'_>, children: &[u32]) -> Option<u32> {
    let has_text = |id: &&u32| view.snapshot.row::<Text>(**id).is_some();
    let mut texts = children.iter().filter(has_text);
    texts.next().filter(|_| texts.next().is_none()).copied()
}

impl Native for Labels {
    fn focus(&self, frame: &mut Frame, rect: Rect, radii: Radii, clip: Clip, palette: Palette) {
        let scale = self.grid.scale().1;
        let width = |dips: f32| [((dips * scale).round() as i32).max(1); 4];
        let outer = width(2.);
        let ink = palette.tone(display::paint::Tone::Edge, [0x000000ff, 0xffffffff]);
        frame.border(rect, radii, outer, [ink; 4], clip);
        let (rect, radii) = inner(rect, radii, outer);
        frame.border(rect, radii, width(1.), [ink ^ 0xffffff00; 4], clip);
    }

    fn grid(&self) -> Grid {
        self.grid
    }

    fn label(
        &mut self,
        view: &View<'_>,
        frame: &mut Frame,
        label: Label<'_>,
        batch: &mut Option<&mut Vec<Quad>>,
    ) -> bool {
        if let Err(e) = self.draw(view, frame, label, None, batch) {
            self.measure.failure.set(Some(e.code()));
        }
        true
    }

    fn paragraph(
        &mut self,
        view: &View<'_>,
        frame: &mut Frame,
        label: Label<'_>,
        palette: Palette,
        batch: &mut Option<&mut Vec<Quad>>,
    ) -> bool {
        let runs = Runs::nested(view, label.id, palette);
        if runs.spans.is_empty() {
            return false;
        }
        if let Err(e) = self.draw(view, frame, label, Some(runs), batch) {
            self.measure.failure.set(Some(e.code()));
        }
        true
    }

    #[cfg(feature = "shell")]
    fn title_height(&mut self, view: &View<'_>, id: u32, text: &str, width: f32) -> f32 {
        let (runs, style) = heading(view, id, text);
        match self.measure.layout(&runs, &style, (width, 1e6)) {
            Ok((_, metrics)) => metrics.height,
            Err(e) => {
                self.measure.failure.set(Some(e.code()));
                0.
            }
        }
    }

    #[cfg(feature = "shell")]
    fn title(
        &mut self,
        view: &View<'_>,
        frame: &mut Frame,
        label: Label<'_>,
        batch: &mut Option<&mut Vec<Quad>>,
    ) -> bool {
        let (runs, _) = heading(view, label.id, label.text);
        if let Err(e) = self.draw(view, frame, label, Some(runs), batch) {
            self.measure.failure.set(Some(e.code()));
        }
        true
    }

    #[cfg(feature = "artwork")]
    fn caption_width(&self, view: &View<'_>, button: u32, text: &str) -> f32 {
        let item = view.snapshot.item(button);
        let own = item.and_then(|item| caption(view, item.children.as_slice()));
        let style = Style {
            face: Face::of(view, own.unwrap_or(button)),
            rtl: false,
            space: WhiteSpace::Nowrap,
            clamp: 0,
            balance: false,
            break_words: false,
            height: None,
        };
        let mut runs = Runs::default();
        runs.push(text, style.space, style.face, None);
        let runs = runs.finish(style.space);
        match self.measure.layout(&runs, &style, (1e6, 1e6)) {
            Ok((_, metrics)) => metrics.width,
            Err(e) => {
                self.measure.failure.set(Some(e.code()));
                0.
            }
        }
    }

    fn pending(&self) -> bool {
        !self.pending.is_empty()
    }

    fn replay(&mut self, frame: &mut Frame, quads: &[Quad]) {
        let mut start = 0;
        for ink in std::mem::take(&mut self.pending) {
            for quad in &quads[start..ink.at] {
                quad.rasterize(frame);
            }
            if let Err(e) = self.paint(frame, &ink) {
                self.measure.failure.set(Some(e.code()));
                return;
            }
            start = ink.at;
        }
        for quad in &quads[start..] {
            quad.rasterize(frame);
        }
    }
}
