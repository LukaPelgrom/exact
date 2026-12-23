//! The converter's reading of a document, written back out as HTML.
//!
//! The same elements, attributes, text and scripts stand in the same places, so
//! the checker selects and visits the same nodes at the same moment. The
//! computed styles given to the engine go inline on authored elements and
//! into positional rules for elements created by the script. Only imports
//! and links for the pinned Ahem face keep their effect. The browser replays
//! this beside the original and refuses any difference in checked boxes.

use crate::{
    css,
    document::{Child, Document, AHEM},
    mutations::{flex::Edit, ScriptAction},
};
use exact_layout::LayoutUnit;
use std::{collections::BTreeMap, fmt::Write};

pub const BEFORE_CLASS: &str = "exact-before-";
const VOID: [&str; 6] = ["br", "hr", "img", "input", "link", "meta"];

/// The URL path the reading of `path` is served at, beside the original so
/// that relative references resolve the same.
pub fn path(path: &str) -> String {
    format!("{path}.exact-reading.html")
}

fn escape(text: &str, attribute: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if attribute => out.push_str("&quot;"),
            '\u{a0}' => out.push_str("&nbsp;"),
            c => out.push(c),
        }
    }
    out
}

#[derive(Default)]
pub struct Styles {
    pub elements: Vec<String>,
    pub before: Vec<Option<String>>,
    pub first: BTreeMap<usize, LineStyle>,
}

#[derive(Clone, Copy, Default)]
pub struct LineStyle {
    pub line: Option<LayoutUnit>,
    pub letter: Option<LayoutUnit>,
}

impl Styles {
    // Select by child position so the reading adds no class that a
    // checker could observe. An appended harness log leaves these paths intact.
    fn positional_rules(&self, doc: &Document<'_>, css: &mut String) {
        if self.first.is_empty() && doc.constructed.range.is_empty() {
            return;
        }
        let mut positions = vec![0; doc.elements.len()];
        for node in &doc.elements {
            let mut n = 0;
            for child in &node.children {
                if let Child::Element(i) = child {
                    n += 1;
                    positions[*i] = n;
                }
            }
        }
        for index in self
            .first
            .keys()
            .copied()
            .chain(doc.constructed.range.clone())
        {
            let mut path = vec![index];
            path.extend(
                doc.ancestors(index)
                    .take_while(|&i| doc.elements[i].name != "body"),
            );
            let mut selector = String::from("body");
            for i in path.into_iter().rev() {
                write!(selector, ">:nth-child({})", positions[i]).unwrap();
            }
            // Reset any declarations written by the script so an omitted
            // property stays visible when replaying the computed styles.
            if doc.constructed.range.contains(&index) {
                write!(css, "{selector}{{all:revert!important;").unwrap();
                for declaration in self.elements[index].split(';').filter(|s| !s.is_empty()) {
                    write!(css, "{declaration}!important;").unwrap();
                }
                css.push('}');
                continue;
            }
            let style = self.first[&index];
            for (pseudo, value) in [("first-line", style.line), ("first-letter", style.letter)] {
                if let Some(height) = value {
                    write!(
                        css,
                        "{selector}::{pseudo}{{line-height:{}px}}",
                        height.to_f64()
                    )
                    .unwrap();
                }
            }
        }
    }

    // Only the target's font-size is rewritten by the script. Any other
    // changed declaration (including a resolved calc) would stay frozen
    // at its initial value in the browser reading.
    pub fn replays_resize(&self, updated: &Self, i: usize, direct: bool) -> bool {
        fn other_declarations(css: &str) -> impl Iterator<Item = &str> {
            css.split(';')
                .filter(|decl| !decl.starts_with("font-size:"))
        }
        self.before[i] == updated.before[i]
            && (self.elements[i] == updated.elements[i]
                || (direct
                    && other_declarations(&self.elements[i])
                        .eq(other_declarations(&updated.elements[i]))))
    }
}

// Both groups get their computed styles by position. A raw shorthand
// overridden by a longhand can read back as empty in the CSSOM.
pub fn group_template(root: scraper::ElementRef<'_>) -> Option<String> {
    let mut tree = root.tree().clone();
    for node in tree.values_mut() {
        if let scraper::Node::Element(element) = node {
            element
                .attrs
                .retain(|(key, _)| key.local.as_str() != "style");
        }
    }
    Some(scraper::ElementRef::wrap(tree.get(root.id())?)?.html())
}

impl crate::mutations::construct::Measurements {
    /// The script adds the reference classes only after cloning. The wrapper
    /// class switches to the final positions after the templates are gone.
    pub fn measured_html(
        &self,
        doc: &Document<'_>,
        styles: &Styles,
        targets: &[usize],
        items: &[usize],
        samples: [&Styles; 2],
    ) -> String {
        let mut css = String::new();
        let mut rules = |selector: &str, reading: &Styles, index: usize| {
            write!(css, "{selector}{{{}}}", reading.elements[index]).unwrap();
            if let Some(before) = &reading.before[index] {
                write!(css, "{selector}::before{{content:'';{before}}}").unwrap();
            }
        };
        for (n, &i) in items.iter().enumerate() {
            let selector = format!(
                "#{}:not(.{})>:nth-child({}).{}",
                self.id,
                self.complete,
                n + 1,
                self.reference
            );
            rules(&format!("{selector}:not(.{})", self.changed), samples[0], i);
            rules(&format!("{selector}.{}", self.changed), samples[1], i);
        }
        for (n, &i) in targets.iter().enumerate() {
            rules(
                &format!("#{}.{}>:nth-child({})", self.id, self.complete, n + 1),
                styles,
                i,
            );
        }
        let mut out = String::from("<!DOCTYPE html>");
        element(doc, styles, &css, 0, &mut out);
        out
    }
}

pub fn html(doc: &Document<'_>, styles: &Styles) -> String {
    let mut out = String::from(if doc.quirks { "" } else { "<!DOCTYPE html>" });
    let mut extra_style = String::new();
    styles.positional_rules(doc, &mut extra_style);
    for (idx, bs) in styles.before.iter().enumerate() {
        if let Some(css) = bs {
            write!(
                extra_style,
                ".{BEFORE_CLASS}{idx}::before{{content:'';{css}}}"
            )
            .unwrap();
        }
    }
    for action in &doc.actions {
        // The reading freezes initial sizes inline. Only the class change
        // overrides them, on the elements checked by both cascades.
        match action {
            ScriptAction::WidthClass {
                index,
                class,
                width,
            } => {
                let id = &doc.elements[*index].attrs["id"];
                write!(extra_style, "#{id}.{class}{{width:{width}!important}}").unwrap();
            }
            ScriptAction::Flex(Edit::AutoHeight { class, query, .. }) => {
                write!(extra_style, "body.{class}>{query}{{height:auto!important}}").unwrap();
            }
            _ => (),
        }
    }
    element(doc, styles, &extra_style, 0, &mut out);
    out
}

fn text_of(doc: &Document<'_>, index: usize) -> String {
    doc.elements[index]
        .children
        .iter()
        .filter_map(|child| match child {
            Child::Text(text) => Some(text.as_str()),
            Child::Element(_) => None,
        })
        .collect()
}

fn element(doc: &Document<'_>, styles: &Styles, extra_style: &str, index: usize, out: &mut String) {
    let node = &doc.elements[index];
    let name = node.name.as_str();
    let stylesheet_link = name == "link"
        && node.attrs.get("rel").is_some_and(|rel| {
            rel.trim_matches(css::space)
                .eq_ignore_ascii_case("stylesheet")
        });
    write!(out, "<{name}").unwrap();
    let has_before = styles.before[index].is_some();
    let mut wrote_class = false;
    for (attribute, value) in &node.attrs {
        if attribute == "style" || (stylesheet_link && attribute == "href" && value != AHEM) {
            continue;
        }
        let attr_out = if name == "svg" && attribute == "viewbox" {
            "viewBox"
        } else {
            attribute.as_str()
        };
        if has_before && attribute == "class" {
            wrote_class = true;
            write!(
                out,
                " class=\"{} {BEFORE_CLASS}{index}\"",
                escape(value, true)
            )
            .unwrap();
        } else {
            write!(out, " {attr_out}=\"{}\"", escape(value, true)).unwrap();
        }
    }
    if has_before && !wrote_class {
        write!(out, " class=\"{BEFORE_CLASS}{index}\"").unwrap();
    }
    if !styles.elements[index].is_empty() {
        write!(out, " style=\"{}\"", escape(&styles.elements[index], true)).unwrap();
    }
    out.push('>');
    if VOID.contains(&name) {
        return;
    }
    match name {
        "style" => {
            // The converter's admission refuses every other import.
            if css::sheet(&text_of(doc, index)).is_ok_and(|(ahem, _)| ahem) {
                write!(out, "@import url({AHEM});").unwrap();
            }
        }
        "script" => out.push_str(&text_of(doc, index)),
        _ => {
            if name == "head" && !extra_style.is_empty() {
                write!(out, "<style>{extra_style}</style>").unwrap();
            }
            if name == "pre"
                && matches!(node.children.first(), Some(Child::Text(text)) if text.starts_with('\n'))
            {
                // The parser drops one newline directly after the start tag.
                out.push('\n');
            }
            for child in &node.children {
                match child {
                    Child::Element(child) => {
                        if *child == doc.constructed.range.start {
                            out.push_str(&doc.constructed.template);
                        } else if !doc.constructed.range.contains(child) {
                            element(doc, styles, extra_style, *child, out);
                        }
                    }
                    Child::Text(text) => out.push_str(&escape(text, false)),
                }
            }
        }
    }
    write!(out, "</{name}>").unwrap();
}
