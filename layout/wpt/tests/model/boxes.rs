//! DOM elements and generated boxes can have different parents and siblings.
use super::*;

impl Resolved {
    pub(super) fn unboxed(parent: Option<&Self>) -> Self {
        Self {
            css: String::new(),
            reading: String::new(),
            unstyled: false,
            only_margins: false,
            normal_flow_path: false,
            nested_grid_box: None,
            font: parent.map_or(FontStyle::default(), |p| p.font),
            display: Display::None,
            table: tables::TableStyle::default(),
            writing: parent.map_or(Writing::default(), |p| p.writing),
            float: FloatSide::None,
            clear: ClearSide::None,
            text_align: TextAlign::Start,
            vertical_align: VerticalAlign::Baseline,
            bidi: UnicodeBidi::Normal,
            hidden: true,
            positioned: false,
            hypothetical_inline: false,
            margin_trim: None,
            size_containment: None,
            flex_item_keywords: FlexItemKeywords::default(),
            basis_keyword: None,
            size_keywords: [None; 2],
            min_size_keywords: [None; 2],
            max_size_keywords: [None; 2],
            grid_areas: None,
            grid_lines: Default::default(),
            grid_placement_raw: [
                ["auto".to_owned(), "auto".to_owned()],
                ["auto".to_owned(), "auto".to_owned()],
            ],
            track_lists: [None, None, None, None],
            subgrid: None,
            abspos_align_self: None,
            abspos_justify_self: None,
            replaced: None,
            authored_aspect_ratio: None,
            unboxed: true,
            intrinsic_box: None,
        }
    }
}

pub(super) fn split_sizes_only(
    doc: &Document<'_>,
    styles: &[Resolved],
    computed: &[parity::Computed],
) -> bool {
    !doc.quirks
        && doc.single_static_check()
        && !doc.rules.iter().any(crate::css::Rule::reads_later_siblings)
        && styles.iter().zip(computed).all(|(s, c)| {
            s.hidden
                || (s.writing == Writing::default()
                    && s.float == FloatSide::None
                    && s.clear == ClearSide::None
                    && s.margin_trim.is_none()
                    && s.replaced.is_none()
                    && matches!(
                        s.display,
                        Display::Block | Display::Inline | Display::FlowRoot | Display::InlineBlock
                    )
                    && c.style.position == Position::Static
                    && c.style.block.is_none()
                    && c.style.aspect_ratio.is_none()
                    && c.style.overflow == [Overflow::Visible; 2])
        })
        && crate::compare::only_subtree_geometry(
            doc,
            |i, axis| {
                styles[i].display == Display::Block
                    && doc.elements[i]
                        .children
                        .iter()
                        .all(|c| matches!(c, Child::Text(t) if axis == 0 || css_whitespace(t)))
            },
            |_| false,
        )
}

// The pinned 16 px serif face fits most ASCII letters in half an em.
// This bound is only for admission. It never supplies a glyph advance.
fn label_bound(label: &str) -> Option<LayoutUnit> {
    let mut width = LayoutUnit::ZERO;
    for byte in label.trim_matches(crate::css::space).bytes() {
        let bound = match byte {
            b'A'..=b'Z' | b'm' | b'w' => 16.,
            b'a'..=b'z' | b'0'..=b'9' | b' ' | b'-' => 8.,
            _ => return None,
        };
        width = width + parity::unit(bound);
    }
    Some(width)
}

pub(super) fn insert_anonymous(
    tree: &mut SimpleTree,
    parent: NodeKey,
    display: Display,
) -> NodeKey {
    let source = tree.style(parent);
    let mut style = BoxStyle {
        display,
        writing: source.writing,
        text_orientation: source.text_orientation,
        ..Default::default()
    };
    style.grid_container.legacy_text_align = source.grid_container.legacy_text_align;
    let mut text = tree.text_style(parent).clone();
    text.vertical_align = VerticalAlign::Baseline;
    text.unicode_bidi = UnicodeBidi::Normal;
    let key = tree.insert(Some(parent), style);
    tree.set_text_style(key, text);
    key
}

impl Build<'_, '_, '_> {
    pub(super) fn insert_before_box(&mut self, index: usize, parent: NodeKey) {
        if let Some((before, _)) = &self.before_boxes[index] {
            let key = self.tree.insert(Some(parent), before.style.clone());
            self.tree.set_text_style(key, before.text.clone());
        }
    }

    pub(super) fn split_inline(
        &mut self,
        index: usize,
        key: NodeKey,
        parent: Option<NodeKey>,
    ) -> Result<(), String> {
        let node = &self.doc.elements[index];
        let (Some(container), Some(parent), Some(block)) =
            (node.parent, parent, flow::only_child(self.doc, index))
        else {
            return Err("block in inline".into());
        };
        let normal = |i: usize| {
            self.computed[i].text.white_space == WhiteSpace::Normal
                && (self.styles[i].font.ready(self.doc) || self.serif_line(i))
        };
        if !self.split_sizes_only
            || !matches!(
                self.styles[container].display,
                Display::Block | Display::FlowRoot | Display::InlineBlock
            )
            || !normal(container)
            || !normal(index)
            || self.computed[block].text.white_space != WhiteSpace::Normal
            || self.styles[index].vertical_align != VerticalAlign::Baseline
            || self.styles[block].display != Display::Block
            || !self.doc.elements[block]
                .children
                .iter()
                .all(|c| matches!(c, Child::Text(t) if css_whitespace(t)))
        {
            return Err("block in inline".into());
        }

        self.lines.split_runs.push(container);
        // Slice the decoration at the break. Each empty inline still
        // contributes its outside edge to the adjoining anonymous line.
        let computed = &self.computed[index];
        let mut opening = computed.style.clone();
        opening.margin[1] = LengthValue::Px(0.);
        opening.padding[1] = LengthValue::Px(0.);
        opening.border.right = LayoutUnit::ZERO;
        self.tree.set_style(key, opening);
        self.node(block, Some(parent), false)?;
        // Auto justification takes the inline parent's normal alignment,
        // even though the block container now owns the layout box.
        let child = self.nodes[block];
        let mut style = self.tree.style(child).clone();
        style.grid_item.justify_self = GridAlignment::Standard(AlignSelf::Normal);
        self.tree.set_style(child, style);
        let mut closing = computed.style.clone();
        closing.margin[3] = LengthValue::Px(0.);
        closing.padding[3] = LengthValue::Px(0.);
        closing.border.left = LayoutUnit::ZERO;
        let end = self.tree.insert(Some(parent), closing);
        self.tree.set_text_style(end, computed.text.clone());
        Ok(())
    }

    // In a shrink-to-fit block each fixed atom supplies the same width
    // to both intrinsic queries. The widest one dominates a label that
    // fits on that line, even before the parent gets an available width.
    pub(super) fn labels_fit(&self, index: usize) -> bool {
        let node = &self.doc.elements[index];
        let Some(body) = node.parent else {
            return false;
        };
        let parent = &self.computed[index].style;
        let unconstrained = |s: &BoxStyle| {
            s.min_size == [LengthValue::Auto; 2]
                && s.max_size == [LengthValue::Auto; 2]
                && s.margin.into_iter().all(LengthValue::is_zero_px)
                && s.padding.into_iter().all(LengthValue::is_zero_px)
        };
        if !self.split_sizes_only
            || self.doc.elements[body].name != "body"
            || !self.styles[0].unstyled
            || !self.styles[body].unstyled
            || parent.display != Display::Block
            || !exact_layout_block::requests_alignment(parent, &self.computed[body].style)
            || !unconstrained(parent)
            || parent.size != [LengthValue::Auto; 2]
            || !self.serif_line(index)
            || !self.doc.stable_when_logging()
        {
            return false;
        }
        let metrics = crate::ahem::line_metrics(DEFAULT_SERIF);
        let line = metrics.ascent + metrics.descent + metrics.line_gap;
        let mut after_atom = false;
        let mut widest_atom = None;
        let mut widest_block = None;
        for child in &node.children {
            let i = match child {
                Child::Text(t) if css_whitespace(t) => continue,
                Child::Text(_) => return false,
                Child::Element(i) => *i,
            };
            let s = &self.computed[i].style;
            if !unconstrained(s)
                || s.border != LayoutSides::default()
                || !self.serif_line(i)
                || self.styles[i].vertical_align != VerticalAlign::Baseline
                || !matches!(s.size[1], LengthValue::Px(h) if h >= line)
                || exact_layout_block::requests_alignment(s, parent)
            {
                return false;
            }
            let [Child::Text(label)] = self.doc.elements[i].children.as_slice() else {
                return false;
            };
            let Some(bound) = label_bound(label) else {
                return false;
            };
            match (s.display, s.size[0]) {
                (Display::InlineBlock, LengthValue::Px(w))
                    if !after_atom && bound <= parity::unit(w) =>
                {
                    widest_atom = widest_atom.max(Some(parity::unit(w)));
                }
                (Display::Block, LengthValue::Auto) => {
                    widest_block = widest_block.max(Some(bound));
                }
                _ => return false,
            }
            after_atom = s.display == Display::InlineBlock;
        }
        matches!((widest_atom, widest_block), (Some(atom), Some(block)) if atom >= block)
    }
}
