//! HTML §15.3.12. The rendered legend precedes the content in the box tree
//! even when selectors and the checker visit it last in the document.
use super::*;
use crate::mutations::ScriptAction;

pub(super) fn prepare(
    doc: &Document<'_>,
    styles: &[Resolved],
    computed: &mut [parity::Computed],
) -> Result<(), String> {
    let mut boxes = doc
        .elements
        .iter()
        .enumerate()
        .filter(|(i, e)| {
            matches!(e.name.as_str(), "fieldset" | "legend") && styles[*i].intrinsic_box.is_none()
        })
        .peekable();
    if boxes.peek().is_none() {
        return Ok(());
    }
    if !doc.stable_when_logging()
        || doc
            .actions
            .iter()
            .any(|a| !matches!(a, ScriptAction::Check { .. }))
    {
        return Err("fieldset context".into());
    }
    let flex_context = !doc.quirks
        && doc.single_static_check()
        && crate::compare::only_border_boxes(doc, |_| true);
    for (id, element) in boxes {
        let parent = element.parent.ok_or("fieldset parent")?;
        let style = &mut computed[id].style;
        let flex_fieldset = element.name == "fieldset" && style.display == Display::Flex;
        if flex_fieldset {
            if !flex_context
                || doc.elements[parent].name != "body"
                || !styles[parent].unstyled
                || styles[parent].display != Display::Block
                || element.children.iter().any(
                    |child| matches!(child, Child::Element(i) if doc.elements[*i].name == "legend"),
                )
            {
                return Err("fieldset context".into());
            }
        } else if element.name == "legend" {
            if doc.elements[parent].name != "fieldset" {
                return Err("legend parent".into());
            }
            style.part = Some(BoxPart::RenderedLegend);
        } else if !atomic(styles[parent].display)
            || style.flex_item_keywords != FlexItemKeywords::default()
            || style.min_size[1] != LengthValue::Auto
        {
            return Err("fieldset context".into());
        }
        let supported = if flex_fieldset {
            let auto_or_px = |v| matches!(v, LengthValue::Auto | LengthValue::Px(_));
            style.writing == Writing::default()
                && matches!(style.position, Position::Static | Position::Relative)
                && style.padding.into_iter().all(LengthValue::is_zero_px)
                && style.size.into_iter().all(auto_or_px)
                && auto_or_px(style.min_size[1])
        } else {
            style.display == Display::Block
                && style.position == Position::Static
                && style.size == [LengthValue::Auto; 2]
        };
        if !supported
            || styles[id].hidden
            || style.float != FloatSide::None
            || style.writing != styles[parent].writing
            || style.max_size != [LengthValue::Auto; 2]
            || style.aspect_ratio.is_some()
            || style.align_content != AlignContent::Normal
            || style.overflow != [Overflow::Visible; 2]
            || style.block.is_some()
            || styles[id].margin_trim.is_some()
            || computed[id].text.white_space != WhiteSpace::Normal
        {
            return Err("fieldset box".into());
        }
    }
    Ok(())
}

impl Build<'_, '_, '_> {
    // The fieldset's minimum constrains the outer box. The anonymous flex
    // box gets 100% of a definite height and otherwise sizes to its items.
    pub(super) fn flex_content(&mut self, index: usize, outer: NodeKey) -> NodeKey {
        let computed = &self.computed[index];
        let style = &computed.style;
        let content = BoxStyle {
            display: Display::Flex,
            size: [LengthValue::Auto, LengthValue::Percent(1.)],
            flex_direction: style.flex_direction,
            flex_wrap: style.flex_wrap,
            gap: style.gap,
            justify_content: style.justify_content,
            align_items: style.align_items,
            ..Default::default()
        };
        let key = self.tree.insert(Some(outer), content);
        self.tree.set_text_style(key, computed.text.clone());
        key
    }

    fn fieldset_lines(&self, index: usize, children: &[Child]) -> bool {
        self.atomic_lines(index, children)
            && children.iter().all(|child| match child {
                Child::Element(id) => self.styles[*id].vertical_align == VerticalAlign::Baseline,
                Child::Text(_) => true,
            })
    }

    pub(super) fn fieldset(
        &mut self,
        index: usize,
        children: &mut Vec<Child>,
        key: NodeKey,
    ) -> Result<(), String> {
        let elements = &self.doc.elements;
        let mut legends = elements[index]
            .children
            .iter()
            .filter_map(|child| match child {
                Child::Element(id)
                    if self.computed[*id].style.part == Some(BoxPart::RenderedLegend) =>
                {
                    Some(*id)
                }
                _ => None,
            });
        let legend = legends.next().ok_or("fieldset legend")?;
        if legends.next().is_some() {
            return Err("multiple legends".into());
        }
        let label = &self.computed[legend].style;
        if label.margin != [LengthValue::Px(0.); 4]
            || label.min_size != [LengthValue::Auto; 2]
            || !self.fieldset_lines(legend, &elements[legend].children)
        {
            return Err("rendered legend".into());
        }
        children.retain(|child| !matches!(child, Child::Element(id) if *id == legend));
        if !self.fieldset_lines(index, children) {
            return Err("fieldset content".into());
        }
        self.node(legend, Some(key), false)
    }
}
