//! A hostless projection of the scene (LLP 1172.023.000).
#![forbid(unsafe_code)]
use exact_scene::{
    BorderPattern, Font, Heading, Kind, Paint, PaintOrder, Role, Snapshot, Text, TextColour,
};
use std::fmt::Write;

pub type Frame = (f32, f32, f32, f32);

/// The scene's accessibility shape; unnamed structural nodes remain in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Accessible {
    pub node: u32,
    pub role: Role,
    pub level: Option<u32>,
    pub name: String,
    pub platform_name: bool,
    pub frame: Frame,
    pub takes_input: bool,
    pub reachable: bool,
    pub children: Vec<Accessible>,
}

/// Scroll clipping at the snapshot's offset zero; other spatial effects remain unspecified.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Clip {
    Unspecified,
    Unclipped,
    Rectangle(Frame),
}

/// A control whose appearance the painter supplies, with the scene's control state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoleDrawing {
    pub role: Role,
    pub flags: u32,
}

/// One node in paint order, including structural nodes with no drawing facts.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawing {
    pub node: u32,
    pub rectangle: Frame,
    pub paint: Option<Paint>,
    pub patterns: u32,
    pub text: Option<String>,
    /// None leaves the font metric or colour to the platform, as the scene specifies.
    pub font: Option<Font>,
    /// Resolved heading style and semantic level; authored text style has already won.
    pub heading: Option<Heading>,
    pub colour: Option<TextColour>,
    pub drawn_by_role: Option<RoleDrawing>,
    pub clip: Clip,
}

/// The two projections name the one revision they read.
#[derive(Clone, Debug, PartialEq)]
pub struct Read {
    pub revision: u64,
    pub accessibility: Vec<Accessible>,
    pub display: Vec<Drawing>,
    /// Covered nodes omitted from `display`; only a transition may show them.
    pub covered: Vec<u32>,
    /// (node, control) pairs omitted from `display` because that control draws their face.
    pub owned: Vec<(u32, u32)>,
}

#[derive(Default)]
struct Accum {
    display: Vec<Drawing>,
    covered: Vec<u32>,
    owned: Vec<(u32, u32)>,
    empty_text: Option<u32>,
}

impl Accum {
    fn draw(
        &mut self,
        s: &Snapshot,
        item: &exact_scene::Item,
        kind: Kind,
        rectangle: Frame,
        heading: Option<Heading>,
        text: Option<String>,
    ) {
        let node = item.node.node;
        if !kind.drawn_by_role()
            && text.as_ref().is_some_and(|t| !t.is_empty())
            && (rectangle.2 <= 0. || rectangle.3 <= 0.)
        {
            self.empty_text.get_or_insert(node);
        }
        self.display.push(Drawing {
            node,
            rectangle,
            paint: s.row::<Paint>(node).map(|(r, _)| *r),
            patterns: s.row::<BorderPattern>(node).map_or(0, |(r, _)| r.styles),
            text,
            font: s
                .row::<Font>(node)
                .map(|(r, _)| *r)
                .or_else(|| heading.map(|h| Font::new(node, h.size))),
            heading,
            colour: s.row::<TextColour>(node).map(|(r, _)| *r),
            drawn_by_role: kind.drawn_by_role().then_some(RoleDrawing {
                role: kind.role(),
                flags: item.node.flags,
            }),
            clip: s.scroll_clip(node).map_or(Clip::Unclipped, Clip::Rectangle),
        });
    }
}

// Even an empty text row separates the runs on a control's face.
fn append_text(s: &Snapshot, node: u32, face: &mut Option<String>) {
    if let Some((_, text)) = s.row::<Text>(node) {
        if let Some(out) = face {
            out.push(' ');
            out.push_str(text);
        } else {
            *face = Some(text.clone());
        }
    }
}

fn walk_node(
    s: &Snapshot,
    node: u32,
    mut out: Option<&mut Accum>,
    mut owner: Option<usize>,
) -> Result<Accessible, String> {
    let missing =
        || format!("node {node} lacks its role, name or frame; publish the missing scene fact");
    let item = s.item(node).ok_or_else(missing)?;
    let role = s.role(node).ok_or_else(missing)?;
    let name = s.content_name(node).ok_or_else(missing)?;
    let frame = s.window_frame(node).ok_or_else(missing)?;
    let heading = s.row::<Heading>(node).map(|(r, _)| *r);
    let mut control = None;
    if let Some(acc) = out.as_deref_mut() {
        let kind = Kind::of(item.node.kind).ok_or_else(missing)?;
        if let Some(index) = owner {
            append_text(s, node, &mut acc.display[index].text);
        }
        if s.navigation_covered(node) {
            acc.covered.push(node);
        } else if let Some(index) = owner {
            acc.owned.push((node, acc.display[index].node));
        } else {
            if kind.drawn_by_role() {
                control = Some(acc.display.len());
                owner = control;
            }
            let text = s.row::<Text>(node).map(|(_, t)| t.clone());
            acc.draw(s, item, kind, frame, heading, text);
        }
    }
    let mut children = Vec::with_capacity(item.children.len());
    for &child in &item.children {
        children.push(walk_node(s, child, out.as_deref_mut(), owner)?);
    }
    if let (Some(index), Some(acc)) = (control, out) {
        let face = &mut acc.display[index].text;
        if face.as_deref() == Some("") {
            *face = None;
        }
    }
    Ok(Accessible {
        node,
        role,
        level: heading.map(|h| h.level),
        platform_name: role == Role::Button && name.is_empty(),
        name,
        frame,
        takes_input: s.takes_input(node),
        reachable: !s.inert(node),
        children,
    })
}

fn walk_roots(s: &Snapshot, mut acc: Option<&mut Accum>) -> Result<Vec<Accessible>, String> {
    if s.header.revision == 0 {
        return Err("no scene revision applied; apply a whole snapshot before reading it".into());
    }
    let mut out = Vec::with_capacity(s.roots().len());
    for &node in s.roots() {
        out.push(walk_node(s, node, acc.as_deref_mut(), None)?);
    }
    Ok(out)
}

/// Accessibility remains readable when drawing needs a fact not yet published.
pub fn read_accessibility(s: &Snapshot) -> Result<Vec<Accessible>, String> {
    walk_roots(s, None)
}

fn face_text(s: &Snapshot, node: u32, out: &mut Option<String>) {
    append_text(s, node, out);
    for &child in &s.item(node).unwrap().children {
        face_text(s, child, out);
    }
}

fn read_paint_ordered(s: &Snapshot, out: &mut Accum) -> Result<(), String> {
    let mut owners = std::collections::HashMap::new();
    for node in s.paint_order() {
        let item = s.item(node).ok_or("missing node; publish the node")?;
        let kind = Kind::of(item.node.kind).ok_or("missing kind; publish its scene kind")?;
        if s.navigation_covered(node) {
            out.covered.push(node);
            continue;
        }
        let owner = s.parent(node).and_then(|p| owners.get(&p).copied());
        if !item.children.is_empty() {
            if let Some(control) = owner.or_else(|| kind.drawn_by_role().then_some(node)) {
                owners.insert(node, control);
            }
        }
        if let Some(control) = owner {
            out.owned.push((node, control));
            continue;
        }
        let frame = s
            .window_frame(node)
            .ok_or("missing frame; publish the node")?;
        let text = if kind.drawn_by_role() {
            let mut face = None;
            face_text(s, node, &mut face);
            face.filter(|text| !text.is_empty())
        } else {
            s.row::<Text>(node).map(|(_, t)| t.clone())
        };
        let heading = s.row::<Heading>(node).map(|(r, _)| *r);
        out.draw(s, item, kind, frame, heading, text);
    }
    Ok(())
}

fn count_display(s: &Snapshot, node: u32) -> usize {
    if s.navigation_covered(node) {
        return 0;
    }
    let Some(item) = s.item(node) else {
        return 0;
    };
    if Kind::of(item.node.kind).is_some_and(Kind::drawn_by_role) {
        return 1;
    }
    1 + item
        .children
        .iter()
        .map(|&c| count_display(s, c))
        .sum::<usize>()
}

/// Read the applied records at scroll offset zero; live offsets await observations.
pub fn read(s: &Snapshot) -> Result<Read, String> {
    s.require_literal_colours("painted")?;
    let mut acc = Accum::default();
    acc.display
        .reserve_exact(s.roots().iter().map(|&n| count_display(s, n)).sum());
    // Without stacking ranks, drawing and accessibility share one structural walk.
    let accessibility = if s.rows::<PaintOrder>().is_empty() {
        walk_roots(s, Some(&mut acc))?
    } else {
        let out = read_accessibility(s)?;
        read_paint_ordered(s, &mut acc)?;
        out
    };
    if let Some(node) = acc.empty_text {
        return Err(format!(
            "text node {node} has an empty frame; publish text placement before drawing it"
        ));
    }
    Ok(Read {
        revision: s.header.revision,
        accessibility,
        display: acc.display,
        covered: acc.covered,
        owned: acc.owned,
    })
}

#[inline]
fn push_u32(out: &mut String, mut n: u32) {
    let mut buf = [0u8; 10];
    let mut i = 10;
    while {
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
        n != 0
    } {}
    out.push_str(std::str::from_utf8(&buf[i..]).expect("ascii"));
}

#[inline]
fn push_frame(out: &mut String, (x, y, w, h): Frame) {
    out.push('(');
    for (idx, v) in [x, y, w, h].into_iter().enumerate() {
        if idx > 0 {
            out.push_str(", ");
        }
        if v.is_sign_positive() && v.fract() == 0.0 && v < 1_000_000.0 {
            push_u32(out, v as u32);
            out.push_str(".0");
        } else {
            write!(out, "{v:?}").unwrap();
        }
    }
    out.push(')');
}

#[inline]
fn push_quoted(out: &mut String, s: &str) {
    if s.bytes()
        .all(|b| (0x20..=0x7e).contains(&b) && !matches!(b, b'"' | b'\\' | b'\''))
    {
        out.push('"');
        out.push_str(s);
        out.push('"');
    } else {
        write!(out, "{s:?}").unwrap();
    }
}

fn push_opt<T: std::fmt::Debug>(out: &mut String, label: &str, v: &Option<T>) {
    let _ = match v {
        Some(x) => write!(out, "{label}Some({x:?})"),
        None => write!(out, "{label}None"),
    };
}

impl Read {
    /// Stable text of roles, names, window bounds, gates and the child relation.
    pub fn accessibility_text(&self) -> String {
        fn write_nodes(out: &mut String, nodes: &[Accessible], depth: usize) {
            for n in nodes {
                for _ in 0..depth {
                    out.push_str("  ");
                }
                push_u32(out, n.node);
                write!(out, " {:?} ", n.role).unwrap();
                push_quoted(out, &n.name);
                out.push(' ');
                push_frame(out, n.frame);
                out.push_str(match (n.takes_input, n.reachable) {
                    (true, true) => " input=true reachable=true\n",
                    (true, false) => " input=true reachable=false\n",
                    (false, true) => " input=false reachable=true\n",
                    (false, false) => " input=false reachable=false\n",
                });
                if let Some(level) = n.level {
                    writeln!(out, "{:width$}level={level}", "", width = depth * 2 + 2).unwrap();
                }
                if n.platform_name {
                    writeln!(out, "{:width$}name=platform", "", width = depth * 2 + 2).unwrap();
                }
                write_nodes(out, &n.children, depth + 1);
            }
        }
        let total = self.display.len() + self.owned.len() + self.covered.len();
        let mut out =
            String::with_capacity(total.max(self.accessibility.len()).saturating_mul(112));
        write_nodes(&mut out, &self.accessibility, 0);
        out
    }

    /// Stable text, one node per line in paint order.
    pub fn display_text(&self) -> String {
        let cap = self.display.len().saturating_mul(160)
            + self.covered.len().saturating_mul(8)
            + self.owned.len().saturating_mul(14);
        let mut out = String::with_capacity(cap);
        for d in &self.display {
            push_u32(&mut out, d.node);
            out.push(' ');
            push_frame(&mut out, d.rectangle);
            push_opt(&mut out, " paint=", &d.paint);
            out.push_str(" patterns=");
            push_u32(&mut out, d.patterns);
            if let Some(t) = &d.text {
                out.push_str(" text=Some(");
                push_quoted(&mut out, t);
                out.push(')');
            } else {
                out.push_str(" text=None");
            }
            push_opt(&mut out, " font=", &d.font);
            push_opt(&mut out, " colour=", &d.colour);
            push_opt(&mut out, " role=", &d.drawn_by_role);
            match d.clip {
                Clip::Unclipped => out.push_str(" clip=Unclipped\n"),
                Clip::Unspecified => out.push_str(" clip=Unspecified\n"),
                Clip::Rectangle(r) => {
                    out.push_str(" clip=Rectangle(");
                    push_frame(&mut out, r);
                    out.push_str(")\n");
                }
            }
        }
        if !self.covered.is_empty() {
            writeln!(out, "covered={:?}", self.covered).unwrap();
        }
        if !self.owned.is_empty() {
            writeln!(out, "owned={:?}", self.owned).unwrap();
        }
        out
    }

    /// A rasterizer must not mistake an unspecified clip for no clip.
    pub fn require_clips(&self) -> Result<(), String> {
        if self.display.iter().any(|d| d.clip == Clip::Unspecified) {
            Err(
                "clip facts are unspecified; publish clip and spatial records before rasterizing"
                    .into(),
            )
        } else {
            Ok(())
        }
    }
}
