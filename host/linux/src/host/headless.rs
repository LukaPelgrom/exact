//! Render a standalone Contract to whole pixels without a display (LLP 1231 D2).
//!
//! Enable `headless` on the `exact-linux` dependency from `host/linux`. Pin the
//! repository revision when reproducible output matters. Use [Session::render]
//! for a still. For video, the caller chooses the frame rate and encodes the
//! pixels. A frame number is an argument to an ordinary Contract action.
//!
//! ```
//! use exact_linux::headless::Session;
//!
//! let source = r#"component App
//!   state currentFrame = 0
//!   action seek(n: number)
//!     currentFrame = n
//!   view
//!     text `${currentFrame}`
//! "#;
//! let mut movie = Session::compile(source, (64, 32))?;
//! for n in 0..2 {
//!     let frame = movie.render_frame("seek", n)?;
//!     assert_eq!(frame.tree()?[0].name, n.to_string());
//!     assert_eq!(frame.pixels.len(), 64 * 32);
//! }
//! # Ok::<(), String>(())
//! ```
//!
//! Use boxes, ASCII text in the built-in bitmap font and images with explicit
//! sizes. Supply decoded images with [Session::set_image]. The CPU painter
//! rounds edges to whole pixels, scales the font in whole steps and applies
//! opacity to each paint. Use `if` to omit a node. Dialogs, `display="none"`,
//! scrolling, justified text and borders other than solid or none are unsupported.
//! Keep state local to the session. It has no router, storage or running clock.
//! Derive time and dimensions from the template or frame number. The session
//! cannot answer `performanceNow()`, `frame()` or `measure()`.
//! Each side of a frame or image takes 1 to 16,384 pixels, up to 16,777,216
//! pixels in total.

use super::Host;
use crate::font;
pub use crate::Picture;
use exact_core_plan::BindingKey;
pub use exact_painted::Accessible;
use exact_plan::{bytecode, Opcode, Plan, Stdlib, Value};
pub use exact_scene::Role;
use exact_schema::{NodeType, PropId, StyleId};

/// A compiled Contract with its own app state and pictures.
pub struct Session {
    host: Host,
    spare: Vec<u32>,
    validation: Result<(), String>,
}

/// Pixels and scene stay together until the next mutable session call.
pub struct Frame<'a> {
    pub width: u32,
    pub height: u32,
    pub revision: u64,
    /// Opaque `0xFFRRGGBB` words in rows from the top left, with no padding.
    pub pixels: &'a [u32],
    scene: &'a exact_scene::Snapshot,
}

impl Frame<'_> {
    /// Build this revision's accessibility tree only when requested.
    pub fn tree(&self) -> Result<Vec<Accessible>, String> {
        exact_painted::read_accessibility(self.scene)
    }
}

fn area((width, height): (u32, u32)) -> Result<usize, String> {
    if !(1..=16384).contains(&width)
        || !(1..=16384).contains(&height)
        || width * height > 16_777_216
    {
        return Err("use 1 to 16384 pixels per side and at most 16777216 pixels in total".into());
    }
    Ok((width * height) as usize)
}

fn admit(plan: &Plan) -> Result<(), String> {
    if plan.router.is_some() || !plan.routes.is_empty() || plan.root_settings_required() {
        return Err("remove routes and persist from the headless template. Use local state".into());
    }
    if exact_core_plan::needs_dialogs(plan) {
        return Err("replace the dialog with a conditional box in the headless template".into());
    }
    for node in plan.nodes.iter() {
        let kind = NodeType::from_wire(node.node_type).ok_or("unknown headless node")?;
        if !matches!(kind, NodeType::View | NodeType::Text | NodeType::Image) {
            return Err(format!(
                "headless cannot draw {}. Use boxes, text or a supplied image",
                kind.name()
            ));
        }
    }
    for binding in plan.bindings.iter() {
        use StyleId::*;
        let Some(style) = binding.style_id() else {
            use PropId::*;
            let prop = PropId::from_wire(binding.id).ok_or("unknown headless property")?;
            if !matches!(
                prop,
                Text | ImageSource
                    | Id
                    | TestId
                    | AccessibilityLabel
                    | AccessibilityRole
                    | AccessibilityHeadingLevel
                    | AccessibilityElementsHidden
                    | SemanticTag
            ) {
                return Err(format!("remove {} from the headless template", prop.name()));
            }
            continue;
        };
        let allow = |choices: &[&str], property: &str| {
            exact_core_plan::binding_closed_values(plan, &binding, |value| {
                choices.contains(&value.as_str()?).then_some(())
            })
            .ok_or_else(|| format!("headless {property} accepts only {}", choices.join(", ")))
        };
        match style {
            BorderStyleTop | BorderStyleRight | BorderStyleBottom | BorderStyleLeft => {
                allow(&["solid", "none"], "border-style")?
            }
            Display => allow(&["block", "flex", "grid"], "display")?,
            TextAlign => allow(&["start", "end", "left", "center", "right"], "text-align")?,
            OverflowX | OverflowY => {
                allow(&["visible", "hidden", "clip"], "overflow-x or overflow-y")?
            }
            PositionType => allow(&["static", "relative", "absolute"], "position")?,
            Width | Height | MinWidth | MinHeight | MaxWidth | MaxHeight | AspectRatio
            | BoxSizing | PaddingTop | PaddingRight | PaddingBottom | PaddingLeft | MarginTop
            | MarginRight | MarginBottom | MarginLeft | Top | Right | Bottom | Left => continue,
            FlexDirection | FlexWrap | FlexGrow | FlexShrink | FlexBasis | JustifyContent
            | JustifyItems | AlignItems | AlignSelf | AlignContent | Order | RowGap | ColumnGap
            | GridAutoFlow | GridTemplateColumns | GridTemplateRows | GridColumn | GridRow => {
                continue
            }
            BorderWidthTop
            | BorderWidthRight
            | BorderWidthBottom
            | BorderWidthLeft
            | BorderColorTop
            | BorderColorRight
            | BorderColorBottom
            | BorderColorLeft
            | BorderRadiusTopLeft
            | BorderRadiusTopRight
            | BorderRadiusBottomLeft
            | BorderRadiusBottomRight => continue,
            BackgroundColor | Opacity | ZIndex | ObjectFit | FontSize | TextColor | WhiteSpace
            | OverflowWrap => continue,
            _ => {
                return Err(format!(
                    "remove {} from the headless template",
                    style.name().replace('_', "-")
                ))
            }
        }
    }
    if !plan.sources.is_empty() || !plan.keyframes.is_empty() || !exact_core_plan::never_wakes(plan)
    {
        return Err("replace timers, animations and data sources with local state and a headless frame action".into());
    }
    let mut service = None;
    plan.each_code(&mut |code| {
        if service.is_none() {
            service = bytecode::instructions_of(plan.code_at(code)).find_map(|step| {
                let ins = step.expect("validated Contract instruction");
                match ins.op {
                    Opcode::Command => Some("commands"),
                    Opcode::Call => match Stdlib::from_wire(ins.args[0] as u8)? {
                        Stdlib::Frame => Some("frame()"),
                        Stdlib::Measure => Some("measure()"),
                        Stdlib::PerformanceNow => Some("performanceNow()"),
                        _ => None,
                    },
                    _ => None,
                }
            });
        }
    });
    if let Some(name) = service {
        return Err(format!("headless templates cannot use {name}. Derive values from local state and the frame number"));
    }
    Ok(())
}

impl Session {
    /// Compile one source string and open it at the given width and height in pixels.
    pub fn compile(source: &str, size: (u32, u32)) -> Result<Self, String> {
        area(size)?;
        let plan = contract::compile(source).map_err(|error| error.to_string())?;
        admit(&plan)?;
        Ok(Self {
            host: Host::boot(plan, "/", (), (), size)?,
            spare: Vec::new(),
            validation: Ok(()),
        })
    }

    /// Supply an image by its Contract source. Pixels are straight `0xRRGGBBAA` words.
    pub fn set_image(&mut self, source: &str, picture: Picture) -> Result<(), String> {
        if picture.pixels.len() != area((picture.width, picture.height))? {
            return Err(format!("supply width × height pixels for {source:?}"));
        }
        if self.host.given.get(source) != Some(&picture) {
            let repaint = self.host.stale() || self.sources().any(|key| key == source);
            self.host.given.insert(source.to_owned(), picture);
            self.host.stale = repaint;
        }
        Ok(())
    }

    /// Invoke a declared root action with the frame number, then render the result.
    /// State persists across calls. To seek in any order, assign the number directly.
    /// If an image is missing, supply it and call [Self::render] to avoid replaying the action.
    pub fn render_frame(&mut self, action: &str, index: u32) -> Result<Frame<'_>, String> {
        self.host
            .engine
            .act_by_name(action, &[Value::Number(index.into())])
            .map_err(|error| format!("{error}. Use a root action like {action}(n: number)"))?;
        self.host.settle()?;
        self.render()
    }

    fn sources(&self) -> impl Iterator<Item = &str> {
        self.host
            .companion
            .nodes
            .values()
            .filter_map(|m| m.image_source.as_deref())
    }

    fn validate_frame(&self) -> Result<(), String> {
        if let Some(source) = self
            .sources()
            .filter(|s| !self.host.given.contains_key(*s))
            .min()
        {
            return Err(format!(
                "supply {source:?} with set_image and retry render()"
            ));
        }
        let text = self.host.snapshot().rows::<exact_scene::Text>();
        for (row, label) in text.values() {
            let meta = self.host.companion.node(row.node);
            let (space, _) = font::ParagraphFacts::wrapping(meta);
            if let Some(c) = font::ParagraphFacts::lines(label, space).find_map(|line| {
                line.chars()
                    .find(|&c| font::FIRST + font::glyph_index(c) as u32 != c as u32)
            }) {
                return Err(format!(
                    "no bitmap glyph for {c:?}. Use printable ASCII or supply an image"
                ));
            }
        }
        Ok(())
    }

    /// Render a still from the current state, reusing unchanged pixels.
    pub fn render(&mut self) -> Result<Frame<'_>, String> {
        if self.host.stale() {
            // Acknowledging the opening frame can release the first action's revision.
            // Only the requested revision needs its assets and glyphs.
            while self.host.stale() {
                let staged = self
                    .host
                    .stage_in(std::mem::take(&mut self.spare), |_, _, _| false);
                self.spare = self.host.present_recycling(staged)?;
            }
            self.validation = self.validate_frame();
        }
        self.validation.clone()?;
        let scene = self.host.snapshot();
        let frame = &self.host.presented().unwrap().frame;
        Ok(Frame {
            width: frame.width,
            height: frame.height,
            pixels: &frame.pixels,
            revision: scene.header.revision,
            scene,
        })
    }
}
