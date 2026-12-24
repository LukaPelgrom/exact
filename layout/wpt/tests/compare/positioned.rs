use crate::{document::Document, model::LaidOut, model_names::flex, parity::unit, VIEWPORT};
use exact_layout::*;

fn reads_block_size(s: &BoxStyle, containing: Writing, calc: &CalcTable) -> bool {
    let [lo, hi] = containing.axis_sides(1);
    let physical = usize::from(!containing.mode.is_vertical());
    let axis = physical ^ usize::from(s.writing.mode.is_vertical());
    // An orthogonal box fits its automatic inline size to the available
    // block size even when only the start inset is specified.
    if axis == 0 && s.size[0] == LengthValue::Auto
        || s.inset[lo].reads_basis(calc)
        || [s.size[axis], s.min_size[axis], s.max_size[axis]]
            .iter()
            .any(|v| {
                v.reads_basis(calc)
                    || v.is_stretch()
                    || *v == LengthValue::Keyword(SizeKeyword::FitContent)
            })
    {
        return true;
    }
    let reversed = containing.reversed_physical_axes()[physical];
    if s.inset[lo] == LengthValue::Auto {
        // With both insets auto the static position can start at the right edge.
        return s.inset[hi] != LengthValue::Auto || reversed;
    }
    // With two insets, a fixed size can still leave space to distribute
    // to automatic margins or self-alignment.
    s.inset[hi] != LengthValue::Auto
        && (!s.size[axis].is_nonneg_finite_px()
            || reversed
            || [s.margin[lo], s.margin[hi]].contains(&LengthValue::Auto)
            || !matches!(
                abspos_self_alignment(s, 1),
                GridAlignment::Standard(AlignSelf::Auto | AlignSelf::Normal)
            ))
}

pub(super) fn check_flex(
    doc: &Document<'_>,
    laid: &LaidOut,
    nodes: &[NodeKey],
    hidden: &[bool],
) -> Result<(), String> {
    let tree = laid.job.tree();
    let visible = |i: usize| !hidden[i] && tree.contains(nodes[i]);
    let style = |i: usize| tree.style(nodes[i]);
    let is_flex = |i| visible(i) && flex(style(i).display);
    // The solver positions viewport children against the root's padding box.
    // Even an automatic inline size can shrink through an aspect ratio.
    let writing = style(0).writing;
    let viewport_inline = unit(VIEWPORT[usize::from(writing.mode.is_vertical())]);
    let fits_viewport = laid.job.arena().with(laid.root, |root| {
        root.border == LayoutSides::default()
            && logical_size(writing, root.size)[0] == viewport_inline
    });
    // A positioned wrapper can pass its size on to a flex box. A positioned
    // descendant can read the same size even if the flex box is static.
    let mut contains_flex = vec![false; nodes.len()];
    for i in (0..nodes.len()).rev().filter(|&i| visible(i)) {
        let s = style(i);
        let subtree = contains_flex[i] || flex(s.display);
        if let Some(p) = doc.elements[i].parent {
            contains_flex[p] |= subtree;
        }
        if !matches!(s.position, Position::Absolute | Position::Fixed)
            || !(subtree || doc.ancestors(i).any(is_flex))
        {
            continue;
        }
        let parent = doc
            .ancestors(i)
            .find(|&p| visible(p) && style(p).position != Position::Static)
            .filter(|_| s.position == Position::Absolute);
        let containing = style(parent.unwrap_or(0));
        if parent.is_none() && !fits_viewport {
            return Err("flex viewport padding box".into());
        }
        if !reads_block_size(s, containing.writing, tree.calc_table()) {
            continue;
        }
        // The document can end before the viewport along the block axis.
        let parent = parent.ok_or(if containing.writing.mode.is_vertical() {
            "flex viewport width"
        } else {
            "flex viewport height"
        })?;
        // After parsing, testharness.js can append its log before the first check.
        let fixed = containing.size[1].is_nonneg_finite_px()
            && [containing.min_size[1], containing.max_size[1]]
                .iter()
                .all(|&v| v == LengthValue::Auto || v.is_nonneg_finite_px());
        if !fixed
            && matches!(doc.elements[parent].name.as_str(), "html" | "body")
            && !doc.checks_during_parse()
            && doc.harness_log().is_none()
        {
            return Err("harness log".into());
        }
    }
    Ok(())
}
