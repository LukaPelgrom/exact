use super::{
    atomic, flow::only_child, inline, parity, BoxStyle, Build, Child, ClearSide, Display, Document,
    FloatSide, FontStyle, LengthValue, LineHeight, Overflow, Position, Resolved, VerticalAlign,
    WhiteSpace, Writing, DEFAULT_SERIF,
};
use crate::mutations::{ElementRef, ScriptAction};

// CSS Text §4.1.1 excludes form feed, which CSS Syntax treats as whitespace.
pub(super) fn collapsible_space(c: char) -> bool {
    matches!(c, ' ' | '\n' | '\t' | '\r')
}

pub(super) fn css_whitespace(text: &str) -> bool {
    text.chars().all(collapsible_space)
}

pub(super) fn plain_block(s: &Resolved) -> bool {
    s.unstyled && s.display == Display::Block && s.writing == Writing::default()
}

fn independent_flow(doc: &Document<'_>, styles: &[Resolved], body: usize) -> bool {
    plain_block(&styles[0])
        && plain_block(&styles[body])
        && doc.actions.is_empty()
        && styles
            .iter()
            .all(|s| !s.positioned && s.float == FloatSide::None)
}

fn group_body(doc: &Document<'_>, styles: &[Resolved], i: usize) -> Option<usize> {
    let parent = doc.elements[i].parent?;
    (styles[i].display == Display::Block
        && styles[i].writing == Writing::default()
        && doc.elements[parent].name == "body")
        .then_some(parent)
}

fn fixed_inline(style: &BoxStyle) -> bool {
    matches!(
        style.display,
        Display::InlineGrid | Display::InlineFlex | Display::InlineBlock
    ) && matches!(style.size, [LengthValue::Px(_), LengthValue::Px(_)])
}

fn only_grid_track_edits(doc: &Document<'_>, grid: impl Fn(usize) -> bool) -> bool {
    let on_grid = |target: &ElementRef| matches!(target, ElementRef::Index(i) if grid(*i));
    doc.actions.iter().all(|action| match action {
        ScriptAction::SetStyle { target, prop, .. } => {
            on_grid(target)
                && matches!(
                    prop.as_str(),
                    "grid-template-columns" | "grid-template-rows"
                )
        }
        ScriptAction::CheckTargets { targets } => targets.iter().all(on_grid),
        _ => false,
    })
}

// Wrapping can change a block's height and move every later group. Only
// sizes inside independently sized atoms survive both changes.
pub(super) fn group_sizes_only(
    doc: &Document<'_>,
    styles: &[Resolved],
    computed: &[parity::Computed],
) -> bool {
    let Some(body) = doc.elements.iter().position(|el| el.name == "body") else {
        return false;
    };
    let in_group = |i: usize| {
        fixed_inline(&computed[i].style)
            && doc.elements[i]
                .parent
                .and_then(|p| group_body(doc, styles, p))
                == Some(body)
    };
    independent_flow(doc, styles, body)
        && crate::compare::only_local_geometry(
            doc,
            |i| in_group(i) || doc.elements[i].parent.is_some_and(in_group),
            |_| false,
        )
}

impl Build<'_, '_, '_> {
    pub(super) fn has_in_flow_block(&self, index: usize) -> bool {
        self.before_boxes[index].is_some()
            || self.doc.elements[index].children.iter().any(|child| {
                let Child::Element(id) = child else {
                    return false;
                };
                let s = &self.styles[*id];
                !s.hidden && !s.positioned && s.float == FloatSide::None && !inline(s.display)
            })
    }

    pub(super) fn subtree_needs_text_metrics(&self, index: usize) -> bool {
        if self.styles[index].hidden
            || self.independent_text.contains(&index)
            || self.single_lines.contains_key(&index)
        {
            return false;
        }
        self.doc.elements[index]
            .children
            .iter()
            .any(|child| match child {
                Child::Text(t) => !css_whitespace(t),
                Child::Element(id) => self.subtree_needs_text_metrics(*id),
            })
    }

    pub(super) fn inline_neighbor<'a>(&self, children: impl Iterator<Item = &'a Child>) -> bool {
        children
            .filter_map(|child| match child {
                Child::Text(text) => (!css_whitespace(text)).then_some(true),
                Child::Element(id) => {
                    let style = &self.styles[*id];
                    let is_clear_br =
                        self.doc.elements[*id].name == "br" && style.clear != ClearSide::None;
                    (!style.hidden && !style.positioned && style.float == FloatSide::None)
                        .then_some(inline(style.display) && !is_clear_br)
                }
            })
            .next()
            .unwrap_or(false)
    }

    pub(super) fn check_unverified_row(&mut self, index: usize) -> Result<(), String> {
        let node = &self.doc.elements[index];
        let style = &self.styles[index];
        // Body labels can move an inline without changing its measured sizes.
        // At image load, only the image and its flex rows have size checks.
        // No assertion reads the height of the line containing the image.
        if (self.doc.quirks && self.independent_text.contains(&index))
            || node.name == "body"
            || self
                .doc
                .loading_image()
                .is_some_and(|image| self.doc.elements[image].parent == Some(index))
            || (inline(style.display)
                && node
                    .parent
                    .is_some_and(|p| self.doc.elements[p].name == "body"))
        {
            return Ok(());
        }
        if group_body(self.doc, self.styles, index).is_none() {
            return Err("font".into());
        }
        if self.group_sizes_only {
            return Ok(());
        }
        let font = style.font;
        let default = FontStyle::default();
        if font.family != default.family
            || font.weight != default.weight
            || font.size != default.size
            || !matches!(font.line_height, LineHeight::Normal)
            || self.computed[index].style.align_content != exact_layout::AlignContent::Normal
            || !node.children.iter().all(|child| match child {
                Child::Text(t) => css_whitespace(t),
                Child::Element(id) => {
                    fixed_inline(&self.computed[*id].style)
                        && self.styles[*id].vertical_align == VerticalAlign::Baseline
                }
            })
        {
            return Err("font".into());
        }
        self.lines.unverified_rows.push(index);
        Ok(())
    }

    fn plain_break(&self, id: usize) -> bool {
        let node = &self.doc.elements[id];
        node.name == "br" && node.attrs.is_empty() && self.styles[id].unstyled
    }

    // Anonymous blocks move each container and its items together. A size
    // can belong to the positioned box itself. An offset needs a positioned
    // ancestor below the body (CSSOM View §7).
    pub(super) fn anonymous_body_lines(&self, body: usize) -> bool {
        let children = &self.doc.elements[body].children;
        let in_positioned_box = |id| {
            std::iter::once(id)
                .chain(self.doc.ancestors(id))
                .any(|i| i > body && self.computed[i].style.position == Position::Relative)
        };
        children
            .iter()
            .any(|child| matches!(child, Child::Text(t) if !css_whitespace(t)))
            && independent_flow(self.doc, self.styles, body)
            && !self.checks_sticky_offset
            && self.before_boxes.iter().all(Option::is_none)
            && self.doc.stable_when_logging()
            && children.iter().all(|child| match *child {
                Child::Text(_) => true,
                Child::Element(i) => {
                    self.styles[i].hidden
                        || matches!(self.styles[i].display, Display::Flex | Display::Grid)
                        || self.plain_break(i)
                }
            })
            && crate::compare::only_local_geometry(self.doc, in_positioned_box, in_positioned_box)
    }

    // A label on its own line moves each inline block with its children.
    // The browser still lays out the labels when checking viewport overflow.
    pub(super) fn independent_label_lines(&self, body: usize) -> bool {
        let style = &self.styles[body];
        let elements = &self.doc.elements;
        let is_break = |child: &Child| matches!(*child, Child::Element(i) if self.plain_break(i));
        // An intrinsically sized body could pass the label's width to a percentage minimum.
        self.styles[0].unstyled
            && style.only_margins
            && style.writing == Writing::default()
            && !self.checks_sticky_offset
            && self.local_geometry_only(body)
            && elements[body].children.split(is_break).all(|line| {
                let label = line
                    .iter()
                    .any(|c| matches!(c, Child::Text(t) if !css_whitespace(t)));
                line.iter().all(|child| match *child {
                    Child::Text(_) => true,
                    Child::Element(i) if self.styles[i].hidden => true,
                    Child::Element(i) => {
                        let s = &self.computed[i].style;
                        !label
                            && s.display == Display::InlineBlock
                            && s.position == Position::Relative
                            && s.size.iter().all(|v| matches!(v, LengthValue::Px(_)))
                    }
                })
            })
    }

    pub(super) fn local_geometry_only(&self, body: usize) -> bool {
        self.doc.actions.is_empty()
            && self
                .styles
                .iter()
                .all(|s| !s.positioned && s.float == FloatSide::None)
            && self.before_boxes.iter().all(Option::is_none)
            && crate::compare::only_local_geometry(
                self.doc,
                |id| id > body,
                |id| {
                    self.doc.elements[id].parent == Some(body)
                        && self.computed[id].style.position == Position::Relative
                },
            )
    }

    // A paragraph can move the floats together. A track edit can resize
    // them, but the paragraph cannot change the space available to the group.
    pub(super) fn precedes_floats(&self, index: usize) -> bool {
        let elements = &self.doc.elements;
        let Some(body) = elements[index].parent else {
            return false;
        };
        let scripted = !self.doc.actions.is_empty();
        let container = &self.styles[body];
        if elements[body].name != "body"
            || !plain_block(&self.styles[0])
            || !self.plain_text_block(index)
            || container.display != Display::Block
            || container.writing != Writing::default()
            || !container.only_margins
            || (!scripted && !container.unstyled)
            || self.before_boxes.iter().any(Option::is_some)
            || self.styles.iter().any(|s| s.positioned)
            || self.checks_sticky_offset
        {
            return false;
        }
        let grid = |id: usize| {
            let style = &self.computed[id].style;
            let sized = if scripted {
                matches!(style.size, [LengthValue::Auto, LengthValue::Px(_)])
            } else {
                style.writing == Writing::default() && matches!(style.size[0], LengthValue::Px(_))
            };
            elements[id].parent == Some(body)
                && self.styles[id].display == Display::Grid
                && style.float != FloatSide::None
                && style.position == Position::Relative
                && sized
        };
        let floated = |i: usize| !self.styles[i].hidden && self.styles[i].float != FloatSide::None;
        let sizes_only = !scripted && crate::compare::only_float_sizes(self.doc, body, floated);
        (sizes_only || elements[index].name == "p")
            && only_grid_track_edits(self.doc, grid)
            && elements[body].children.iter().all(|child| match *child {
                Child::Text(ref text) => css_whitespace(text),
                Child::Element(i) if i == index || self.styles[i].hidden => true,
                Child::Element(i) if i < index => {
                    plain_block(&self.styles[i]) && elements[i].children.is_empty()
                }
                Child::Element(i) if (sizes_only || scripted) && elements[i].name == "br" => {
                    self.styles[i].clear == ClearSide::Both
                }
                Child::Element(i) if sizes_only => floated(i),
                Child::Element(i) => grid(i),
            })
            && (sizes_only
                || crate::compare::only_local_geometry(
                    self.doc,
                    |i| grid(i) || elements[i].parent.is_some_and(grid),
                    grid,
                ))
    }

    // Every glyph advance is zero at this size. Keep the collapsible
    // spaces in the line breaker so adjacent inline grids can still wrap.
    pub(super) fn zero_grid_spaces(&self, index: usize, children: &[Child]) -> bool {
        self.doc.elements[index].name == "body"
            && self.styles[index].font.size == 0.
            && self.computed[index].text.white_space == WhiteSpace::Normal
            && self.doc.actions.is_empty()
            && self.before_boxes.iter().all(Option::is_none)
            && children.iter().all(|child| match child {
                Child::Text(t) => css_whitespace(t),
                Child::Element(i) => {
                    let style = &self.computed[*i].style;
                    style.display == Display::InlineGrid
                        && style.position == Position::Static
                        && style.float == FloatSide::None
                        && !self.subtree_needs_text_metrics(*i)
                }
            })
    }

    pub(super) fn serif_line(&self, i: usize) -> bool {
        let text = &self.computed[i].text;
        self.styles[i].writing == Writing::default()
            && text.font.font.at_size(text.font.size) == DEFAULT_SERIF
            && text.white_space == WhiteSpace::Normal
            && text.line_height.is_none()
            && self.before_boxes[i].is_none()
    }

    // A nested inline-block adds a line and its strut (CSS 2 §10.8.1).
    // An empty block scroller can export a baseline even without a line.
    fn baseline_atom(&self, i: usize) -> bool {
        let baseline = |id: usize| {
            let s = &self.styles[id];
            let margins = self.computed[id].style.margin;
            !s.positioned
                && s.float == FloatSide::None
                && s.writing == Writing::default()
                && s.vertical_align == VerticalAlign::Baseline
                && self.before_boxes[id].is_none()
                && margins.into_iter().all(LengthValue::is_nonneg_finite_px)
        };
        let empty =
            |id: usize| self.leaves[id].is_none() && self.doc.elements[id].children.is_empty();
        if !baseline(i) {
            return false;
        }
        match self.styles[i].display {
            Display::Inline => self.styles[i].replaced.is_some(),
            Display::InlineBlock if empty(i) => true,
            Display::InlineBlock => {
                self.serif_line(i)
                    && self.computed[i].style.overflow == [Overflow::Visible; 2]
                    && only_child(self.doc, i).is_some_and(|child| {
                        baseline(child)
                            && empty(child)
                            && match self.styles[child].display {
                                Display::InlineBlock => true,
                                Display::Block => !self.computed[child].style.is_scroll_container(),
                                _ => false,
                            }
                    })
            }
            _ => false,
        }
    }

    // Block flex containers get their width from the body or a fixed
    // inline block. Moving that block to another line leaves the offer intact.
    fn flex_widths(&self, body: usize) -> bool {
        let doc = self.doc;
        let flex = |i: usize| self.styles[i].display == Display::Flex;
        let wrapper = |i: usize| {
            let s = &self.computed[i].style;
            s.display == Display::InlineBlock
                && s.size[0].is_nonneg_finite_px()
                && only_child(doc, i).is_some_and(flex)
        };
        let direct = |i: usize| doc.elements[i].parent == Some(body);
        doc.elements[body].name == "body"
            && !doc.quirks
            && doc.single_static_check()
            && plain_block(&self.styles[0])
            && plain_block(&self.styles[body])
            && !doc
                .rules
                .iter()
                .any(|r| r.reads_later_siblings() || r.styles_first_line())
            && self.before_boxes.iter().all(Option::is_none)
            && !self.subtree_needs_text_metrics(body)
            && self.computed.iter().all(|c| {
                c.style.position == Position::Static
                    && c.style.float == FloatSide::None
                    && c.style.writing == Writing::default()
            })
            && doc.elements[body]
                .children
                .iter()
                .all(|child| match *child {
                    Child::Text(ref t) => css_whitespace(t),
                    Child::Element(i) => flex(i) || wrapper(i) || self.baseline_atom(i),
                })
            && crate::compare::only_subtree_geometry(
                doc,
                |i, axis| {
                    axis == 0
                        && flex(i)
                        && (direct(i)
                            || doc.elements[i]
                                .parent
                                .is_some_and(|p| direct(p) && wrapper(p)))
                },
                |_| false,
            )
    }

    // check-layout-th.js counts the leading log as a test and accumulates
    // expectations over the call. The status text fits on its own line,
    // bounded by the body strut and the following block flex container.
    pub(super) fn flex_progress_log(&self) -> Option<usize> {
        let doc = self.doc;
        let &[body, log] = doc.checked.first()?.as_slice() else {
            return None;
        };
        let node = &doc.elements[log];
        if doc.checked.len() < 2
            || node.name != "div"
            || node.attrs.len() != 1
            || !node.children.is_empty()
            || doc.unique_id("log") != Some(log)
            || !self.flex_widths(body)
        {
            return None;
        }
        let mut siblings = doc.elements[body].children.iter().filter_map(|c| match c {
            Child::Element(i) => Some(*i),
            _ => None,
        });
        let rules = doc.cascades().nth(log)?.ok()?.physical(Writing::default());
        (siblings.next() == Some(log)
            && self.styles[siblings.next()?].display == Display::Flex
            && self.styles[log].display == Display::InlineBlock
            && matches!(self.styles[log].font.line_height,
                LineHeight::Px(n) | LineHeight::Factor(n) if n == 0.)
            && rules
                .keys()
                .all(|k| matches!(k.as_str(), "display" | "line-height")))
        .then_some(log)
    }

    pub(super) fn serif_spaces(&self, index: usize, children: &[Child]) -> bool {
        if self.doc.loading_image().is_some() {
            // image_labels admits only a nonbreaking space and collapsible
            // whitespace in a flex row. The space forms an anonymous item.
            return self.styles[index].display == Display::Flex && self.serif_line(index);
        }
        if self.doc.quirks
            || !self.doc.actions.is_empty()
            || self.styles[index].display != Display::Block
            || !self.serif_line(index)
        {
            return false;
        }
        if children.iter().all(|child| match child {
            Child::Text(t) => css_whitespace(t),
            Child::Element(id) => self.baseline_atom(*id),
        }) {
            return true;
        }
        if self.doc.elements[index].name != "body" {
            return false;
        }
        self.flex_progress.is_some() || self.doc.stable_when_logging() && self.flex_widths(index)
    }

    pub(super) fn atomic_gaps(&self, index: usize, children: &[Child]) -> bool {
        if self.checks_sticky_offset || self.styles[index].font.ready(self.doc) {
            return false;
        }
        if self.doc.elements[index].name != "body" {
            let Some(body) = group_body(self.doc, self.styles, index) else {
                return false;
            };
            if self.computed[index].text.white_space != WhiteSpace::Normal {
                return false;
            }
            if self.separate_replaced_lines(index, children) {
                return independent_flow(self.doc, self.styles, body);
            }
            return self.group_sizes_only
                && children.iter().all(|child| match child {
                    Child::Text(t) => css_whitespace(t),
                    Child::Element(id) => {
                        fixed_inline(&self.computed[*id].style)
                            && !self.subtree_needs_text_metrics(*id)
                    }
                });
        }
        let only_inline_containers = children.iter().all(|child| match child {
            Child::Text(t) => css_whitespace(t),
            Child::Element(id) => {
                let s = &self.styles[*id];
                s.hidden
                    || s.positioned
                    || s.float != FloatSide::None
                    || self.doc.elements[*id].name == "br"
                    || (inline(s.display)
                        && s.display != Display::Inline
                        && (!self.subtree_needs_text_metrics(*id)
                            || (s.font.ready(self.doc) && atomic(s.display))))
            }
        });
        (only_inline_containers || self.independent_inline_spacing(index, children))
            && crate::compare::only_local_geometry(
                self.doc,
                |id| id > index,
                |id| {
                    self.doc.elements[id].parent == Some(index)
                        && self.computed[id].style.position == Position::Relative
                },
            )
    }

    // Replaced inlines and inline containers take their available width from
    // the containing block. A space may move them to another line, so the
    // checker must observe only geometry local to each box.
    fn independent_inline_spacing(&self, body: usize, children: &[Child]) -> bool {
        if self.before_boxes.iter().any(Option::is_some) {
            return false;
        }
        let in_flow = independent_flow(self.doc, self.styles, body);
        if !in_flow && !self.absolute_rows(body) {
            return false;
        }
        children.iter().all(|child| match child {
            Child::Text(t) => css_whitespace(t),
            Child::Element(id) if !in_flow && self.plain_break(*id) => true,
            Child::Element(id) => match self.styles[*id].display {
                Display::InlineGrid | Display::InlineFlex => in_flow,
                Display::InlineBlock => true,
                Display::Inline => in_flow && self.leaves[*id].is_some(),
                Display::Block => {
                    self.styles[*id].writing == Writing::default()
                        && self.computed[*id].style.position == Position::Static
                        && self.doc.elements[*id].children.is_empty()
                }
                _ => false,
            },
        })
    }

    // A rule or a break can move an entire row. An absolute child's
    // offsets are measured from its own inline-block's padding edge.
    fn absolute_rows(&self, body: usize) -> bool {
        let container = |i: usize| {
            self.doc.elements[i].parent == Some(body)
                && self.styles[i].display == Display::InlineBlock
        };
        let item = |i: usize| self.doc.elements[i].parent.is_some_and(container);
        !self.doc.quirks
            && plain_block(&self.styles[0])
            && plain_block(&self.styles[body])
            && self.doc.actions.is_empty()
            && self.doc.stable_when_logging()
            && self.styles.iter().enumerate().all(|(i, s)| {
                if s.float != FloatSide::None {
                    return false;
                }
                if item(i) {
                    super::flow::local_absolute(self.doc, self.computed, i)
                } else {
                    !s.positioned
                }
            })
            && crate::compare::only_local_geometry(self.doc, item, container)
    }

    pub(super) fn plain_text_block(&self, id: usize) -> bool {
        plain_block(&self.styles[id])
            && !self.styles[id].font.monospace()
            && self.doc.elements[id]
                .children
                .iter()
                .all(|c| matches!(c, Child::Text(_)))
    }

    // A scroll container establishes its own formatting context. Text in
    // sibling blocks can move it, but cannot size it or position its children.
    pub(super) fn local_scroll_checks(&self, body: usize) -> bool {
        let scroll = |id: usize| self.computed[id].style.is_scroll_container();
        let direct = |id: usize| self.doc.elements[id].parent == Some(body);
        !self.checks_sticky_offset
            && independent_flow(self.doc, self.styles, body)
            && self.before_boxes.iter().all(Option::is_none)
            && self.doc.elements[body]
                .children
                .iter()
                .all(|child| match child {
                    Child::Text(t) => css_whitespace(t),
                    Child::Element(id) => {
                        let s = &self.styles[*id];
                        s.hidden
                            || self.plain_text_block(*id)
                            || match s.display {
                                Display::Flex | Display::Grid => true,
                                Display::Block | Display::InlineBlock => scroll(*id),
                                _ => false,
                            }
                    }
                })
            && crate::compare::only_local_geometry(
                self.doc,
                |id| {
                    (direct(id) && scroll(id))
                        || self.doc.elements[id].parent.is_some_and(|p| {
                            direct(p)
                                && (scroll(p) || (atomic(self.styles[p].display) && scroll(id)))
                        })
                },
                |p| direct(p) && scroll(p) && self.computed[p].style.position == Position::Relative,
            )
    }
}
