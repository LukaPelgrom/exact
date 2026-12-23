use super::{
    css_whitespace, flow::only_child, parity, BoxStyle, Build, Child, Display, Document, FloatSide,
    LengthValue, Position, WhiteSpace, Writing,
};
use exact_layout::{LayoutUnit, LineBreak, OverflowWrap, TextWrap, VerticalAlign, WordBreak};

pub(super) fn single_replaced_atom(
    doc: &Document<'_>,
    computed: &[parity::Computed],
    i: usize,
) -> bool {
    replaced_child(doc, computed, i)
        .is_some_and(|child| child.size.into_iter().all(LengthValue::is_nonneg_finite_px))
}

fn replaced_child<'a>(
    doc: &Document<'_>,
    computed: &'a [parity::Computed],
    i: usize,
) -> Option<&'a BoxStyle> {
    let container = &computed[i].style;
    if !matches!(
        container.display,
        Display::InlineBlock | Display::InlineFlex | Display::InlineGrid
    ) || container.position != Position::Static
        || container.writing != Writing::default()
        || container.aspect_ratio.is_some()
        || computed[i].text.white_space != WhiteSpace::Normal
    {
        return None;
    }
    let item = &computed[only_child(doc, i)?].style;
    (item.leaf_sizing.is_replaced()
        && item.position == Position::Static
        && item.float == FloatSide::None)
        .then_some(item)
}

// A preceding paragraph can move the float but cannot change the height
// that supplies its sole replaced child's intrinsic width (CSS Sizing 3 §5.2).
pub(super) fn height_sized_float(
    doc: &Document<'_>,
    computed: &[parity::Computed],
    mut i: usize,
) -> bool {
    let block = |i: usize| {
        let s = &computed[i].style;
        s.display == Display::Block
            && s.position == Position::Static
            && s.writing == Writing::default()
            && s.size[0] == LengthValue::Auto
            && (s.size[1].is_nonneg_finite_px() || s.size[1].is_percentage())
            && s.margin.iter().all(|m| m.is_zero_px())
            && computed[i].text.white_space == WhiteSpace::Normal
    };
    if !computed[i].style.size[1].is_nonneg_finite_px() {
        return false;
    }
    while block(i) {
        let Some(child) = only_child(doc, i) else {
            return false;
        };
        if computed[i].style.float != FloatSide::None {
            let leaf = &computed[child].style;
            return block(child) && leaf.float == FloatSide::None && leaf.leaf_sizing.is_replaced();
        }
        i = child;
    }
    false
}

impl Build<'_, '_, '_> {
    pub(super) fn check_image_line(&self, parent: usize, children: &[Child]) -> Result<(), String> {
        let image = |i: usize| {
            self.styles[i]
                .replaced
                .as_ref()
                .is_some_and(|r| r.css_sized_without_src())
        };
        if !children
            .iter()
            .any(|c| matches!(c, Child::Element(i) if image(*i)))
        {
            return Ok(());
        }
        let font = self.styles[parent].font;
        let height = self.computed[parent].text.line_height;
        let plain = |i: usize| {
            let text = &self.computed[i].text;
            self.styles[i].font.ready(self.doc)
                && self.styles[i].font.size == font.size
                && text.line_height == height
                && text.white_space == WhiteSpace::Normal
                && text.line_break == LineBreak::Auto
                && text.overflow_wrap == OverflowWrap::Normal
                && text.word_break == WordBreak::Normal
                && text.text_wrap == TextWrap::Wrap
                && text.letter_spacing == LayoutUnit::ZERO
                && text.word_spacing == LayoutUnit::ZERO
                && self.before_boxes[i].is_none()
        };
        // The pinned browser caps font size at 10,000 px. Ahem's ascent
        // and descent are integral at multiples of five pixels.
        if self.doc.quirks
            || !self.doc.actions.is_empty()
            || !plain(parent)
            || font.size > 10_000.
            || font.size % 5. != 0.
            || height.is_some_and(|h| h.to_f64().fract() != 0.)
        {
            return Err("inline image context".into());
        }
        // Punctuation can suppress the soft break next to an image.
        let words = |t: &str| {
            t.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b' ' | b'\t' | b'\n' | b'\r'))
        };
        for (position, child) in children.iter().enumerate() {
            let i = match child {
                Child::Text(t) if words(t) => continue,
                Child::Element(i) if plain(*i) => *i,
                _ => return Err("inline image context".into()),
            };
            let previous = children[..position].last();
            let s = &self.computed[i].style;
            if image(i) {
                // A separate space can wrap before a negative margin or
                // disappear after an overflowing image.
                let gap =
                    matches!(previous, Some(Child::Text(t)) if t.ends_with(char::is_whitespace));
                if gap
                    && ![s.margin[1], s.margin[3]]
                        .into_iter()
                        .all(LengthValue::is_nonneg_finite_px)
                {
                    return Err("inline image context".into());
                }
                continue;
            }
            // A second inline edge can change the break after the word.
            let runs = &self.doc.elements[i].children;
            if !matches!(previous, Some(Child::Element(j)) if image(*j))
                || !matches!(&runs[..], [Child::Text(t)] if !t.is_empty() && t.trim() == t && words(t))
                || self.leaves[i].is_some()
                || s.display != Display::Inline
                || s.writing != Writing::default()
                || s.position != Position::Static
                || s.float != FloatSide::None
                || self.computed[i].text.vertical_align != VerticalAlign::Baseline
                || !s.margin[1].is_zero_px()
                || !s.padding[1].is_zero_px()
                || s.border.right != LayoutUnit::ZERO
            {
                return Err("inline image context".into());
            }
        }
        Ok(())
    }

    // If each inline block's margins alone exceed the line width,
    // the spaces between boxes collapse at line edges.
    pub(super) fn separate_replaced_lines(&self, index: usize, children: &[Child]) -> bool {
        let LengthValue::Px(width) = self.computed[index].style.size[0] else {
            return false;
        };
        let width = parity::unit(width);
        self.styles[index].normal_flow_path
            && children.iter().any(|c| matches!(c, Child::Text(_)))
            && children.iter().all(|child| match *child {
                Child::Text(ref text) => css_whitespace(text),
                Child::Element(i) => {
                    let item = &self.computed[i].style;
                    let [_, LengthValue::Px(right), _, LengthValue::Px(left)] = item.margin else {
                        return false;
                    };
                    item.display == Display::InlineBlock
                        && [left, right].iter().all(|&m| m >= 0. && m.fract() == 0.)
                        && parity::unit(left) + parity::unit(right) > width
                        && replaced_child(self.doc, self.computed, i).is_some()
                }
            })
            && crate::compare::only_item_widths(self.doc, index)
            && self.before_boxes.iter().all(Option::is_none)
    }

    /// Anonymous lines in normal flow translate the blocks between them
    /// without sizing their replaced content (CSS 2 §§9.2.1.1 and 9.4.1).
    /// The browser still lays out the text and checks both viewport axes.
    pub(super) fn independent_replaced_sizes(&self, body: usize) -> bool {
        if !self.doc.actions.is_empty()
            || self.before_boxes.iter().any(Option::is_some)
            || [0, body].iter().any(|&i| {
                let s = &self.styles[i];
                !s.unstyled || s.writing != Writing::default() || s.display != Display::Block
            })
            || self
                .computed
                .iter()
                .any(|c| c.style.position != Position::Static || c.style.float != FloatSide::None)
        {
            return false;
        }
        let mut replaced = false;
        for child in &self.doc.elements[body].children {
            let Child::Element(i) = *child else { continue };
            let container = &self.styles[i];
            if container.hidden {
                continue;
            }
            if !matches!(
                container.display,
                Display::Block | Display::Flex | Display::Grid | Display::FlowRoot
            ) || container.replaced.is_some()
                || self.computed[i]
                    .style
                    .overflow
                    .contains(&exact_layout::Overflow::Auto)
            {
                return false;
            }
            for content in &self.doc.elements[i].children {
                match content {
                    Child::Text(t) if css_whitespace(t) => (),
                    Child::Element(j) if self.styles[*j].hidden => (),
                    Child::Element(j) if self.leaves[*j].is_some() => replaced = true,
                    _ => return false,
                }
            }
        }
        replaced && crate::compare::only_replaced_sizes(self.doc, body)
    }
}
