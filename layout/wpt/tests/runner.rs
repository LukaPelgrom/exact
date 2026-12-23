//! Replay literal style writes in a persistent layout job. Offset reads and
//! checker calls flush pending edits through transactional revalidation.

use crate::{
    ahem::{FaceSizes, Font},
    compare::{Checks, Progress, Reading},
    document::{metadata, Child, Document},
    input::Files,
    model::{self, LaidOut},
    mutations::{flex::Edit, ElementRef, ScriptAction},
    Outcome,
};
use exact_layout::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

mod measurements;

fn publish(laid: &mut LaidOut, root_node: NodeKey) -> Result<Result<(), LayoutRefusal>, String> {
    let writing = laid.job.tree().style(root_node).writing;
    let vp = if writing.mode.is_vertical() {
        [crate::VIEWPORT[1], crate::VIEWPORT[0]]
    } else {
        crate::VIEWPORT
    };
    let mut space = ConstraintSpace::root(
        vp.map(|px| Available::Definite(crate::parity::unit(px))),
        EnvRevision(1),
    );
    space.writing = writing;
    let solver = match laid.job.tree().style(root_node).display {
        Display::Flex => Solver::Flex,
        Display::Grid => Solver::Grid,
        _ => Solver::Block,
    };
    let slices = LayoutCheckpoints::default();
    let roots = [(root_node, space, solver)];
    let reval_res = {
        let mut fut = laid.job.txn_revalidate_roots(&roots, &slices);
        loop {
            let mut budget = Budget::new(4096);
            match slices.poll(fut.as_mut(), &mut budget) {
                std::task::Poll::Ready(res) => break res,
                std::task::Poll::Pending => (),
            }
        }
    };
    while !laid.job.commit_txn(&mut Budget::new(4096)) {}
    match reval_res {
        Ok(_) => {
            laid.root = laid.job.accepted_root().unwrap_or(laid.root);
            Ok(Ok(()))
        }
        Err(LayoutRefusal::InvalidLength(_)) => Err("length out of range".into()),
        Err(reason) => Ok(Err(reason)),
    }
}

// check-layout-th.js registers a test for each selected node but accumulates
// checkedLayout across the whole call. Grids waiting for their first edit
// must still be visited, then checked by the same query after that edit.
fn staged_grids(doc: &Document<'_>, case: &model::Case) -> Option<BTreeSet<usize>> {
    if doc.calls < 2 || doc.inline_call {
        return None;
    }
    let body = ElementRef::Body.resolve(doc)?;
    let mut edited = BTreeSet::new();
    let mut measured = BTreeSet::new();
    let mut queries = Vec::new();
    for action in &doc.actions {
        match action {
            ScriptAction::SetStyle {
                target: ElementRef::Index(i),
                prop,
                ..
            } if matches!(
                prop.as_str(),
                "grid-template-rows" | "grid-template-columns"
            ) =>
            {
                let style = case.tree().style(case.nodes[*i]);
                if doc.elements[*i].parent != Some(body)
                    || style.display != Display::Grid
                    || style.position != Position::Relative
                    || style.float != FloatSide::None
                    || style.margin != [LengthValue::Px(0.); 4]
                {
                    return None;
                }
                edited.insert(*i);
            }
            ScriptAction::SetDataAttr {
                target: ElementRef::Index(i),
                ..
            } => {
                measured.insert(doc.elements[*i].parent?);
            }
            ScriptAction::Check {
                selectors,
                done: false,
            } if !edited.is_empty() && edited == measured => {
                queries.push(selectors);
            }
            _ => return None,
        }
    }
    if edited.len() < 2
        || !doc.stable_when_logging()
        || !doc.rules.iter().all(crate::css::Rule::class_list)
        || [0, body].into_iter().any(|i| {
            doc.elements[i]
                .attrs
                .keys()
                .any(|k| !matches!(k.as_str(), "lang" | "onload"))
        })
        || !doc.elements[body].children.iter().all(|child| match child {
            Child::Text(s) => s.chars().all(crate::css::space),
            Child::Element(i) => metadata(&doc.elements[*i].name) || edited.contains(i),
        })
    {
        return None;
    }
    queries
        .iter()
        .all(|query| {
            doc.select_indices(query)
                .into_iter()
                .eq(edited.iter().copied())
        })
        .then_some(edited)
}

/// Execute a scripted WPT document (with `doc.actions` non-empty) using real
/// `LayoutJob` incremental transactions and return the combined `Outcome`,
/// `Reading`, layout area, and reading HTML.
pub fn evaluate_scripted(
    doc: &Document<'_>,
    path: &str,
    files: &Files,
    font: &Font<'_>,
    select: impl Fn(&str) -> bool,
) -> Result<(Outcome, Reading, &'static str, String), String> {
    let mut inline_overrides: BTreeMap<usize, BTreeMap<String, String>> = BTreeMap::new();
    let mut attr_overrides = crate::compare::AttributeWrites::new();

    // Build initial model and start a persistent `LayoutSession`.
    let mut faces = FaceSizes::default();
    let mut initial_case =
        model::convert_with_overrides(doc, path, files, font, &inline_overrides, &mut faces)?;
    let area = initial_case.area;
    let mut grids = staged_grids(doc, &initial_case);
    let mut after_first = false;
    let initial_reading = std::mem::take(&mut initial_case.reading);
    let html_reading = crate::reading::html(doc, &initial_reading);
    let nodes = initial_case.nodes.clone();
    let mut hidden = initial_case.hidden.clone();
    let mut rtl = initial_case.rtl;

    let (mut laid, mut prev_styles) = {
        let styles_snapshot: Vec<BoxStyle> = nodes
            .iter()
            .map(|&k| initial_case.tree().style(k).clone())
            .collect();
        let laid = match initial_case.run() {
            Ok(laid) => laid,
            Err(LayoutRefusal::InvalidLength(_)) => return Err("length out of range".into()),
            Err(reason) => {
                return Ok((
                    Outcome::Refused(format!("{reason:?}")),
                    Reading::default(),
                    area,
                    html_reading,
                ));
            }
        };
        (laid, styles_snapshot)
    };

    // Precompute subtree sizes for checker visit lists.
    let mut subtree = vec![1usize; doc.elements.len()];
    for idx in (1..subtree.len()).rev() {
        if let Some(parent) = doc.elements[idx].parent {
            subtree[parent] += subtree[idx];
        }
    }

    let resolve_target =
        |target: &ElementRef| target.resolve(doc).ok_or_else(|| "script".to_owned());
    let mut styles_dirty = false;
    let mut changed_field = None;
    let mut loaded_image = None;
    // Remove each root once. After commit, skip the entire subtree by DOM index.
    let mut pending_removals = BTreeSet::new();
    let mut removed = BTreeSet::new();
    let mut temporary = None;
    let mut total = Reading {
        harness_tests: doc.harness_tests,
        calls: doc.calls,
        ..Reading::default()
    };
    let mut total_visits = 0usize;

    fn apply_styles(
        doc: &Document<'_>,
        path: &str,
        files: &Files,
        font: &Font<'_>,
        faces: &mut FaceSizes,
        nodes: &[NodeKey],
        laid: &mut LaidOut,
        prev_styles: &mut [BoxStyle],
        hidden: &mut Vec<bool>,
        rtl: &mut bool,
        initial_reading: &crate::reading::Styles,
        overrides: &BTreeMap<usize, BTreeMap<String, String>>,
        removed: &BTreeSet<usize>,
    ) -> Result<(), String> {
        let updated = model::convert_with_overrides(doc, path, files, font, overrides, faces)?;
        let resize_only = overrides
            .values()
            .all(|props| props.keys().all(|p| p == "font-size"));
        let elements: BTreeSet<_> = nodes.iter().copied().collect();
        let removed_keys: BTreeSet<_> = removed.iter().map(|&i| updated.nodes[i]).collect();
        let live = nodes
            .iter()
            .enumerate()
            .filter(|(i, _)| !removed.contains(i));
        for (i, &key) in live.clone() {
            let new_key = updated.nodes[i];
            if resize_only
                && !initial_reading.replays_resize(&updated.reading, i, overrides.contains_key(&i))
            {
                return Err("script dynamic font".into());
            }
            if updated.tree().text_style(new_key) != laid.job.tree().text_style(key) {
                // The transaction addresses DOM elements. Anonymous and generated
                // boxes would otherwise retain the old text style.
                let elements = doc.elements[i]
                    .children
                    .iter()
                    .filter(|child| matches!(child, crate::document::Child::Element(_)))
                    .count();
                if !resize_only
                    || !updated.verified_font[i]
                    || updated.tree().has_measured_leaf(new_key)
                    || updated.tree().children(new_key).len() != elements
                {
                    return Err("script dynamic font".into());
                }
            }
            // The transaction only targets DOM elements. Anonymous text
            // and generated boxes must keep their original content and style.
            let old = laid.job.tree();
            let new = updated.tree();
            // The fresh conversion still includes detached DOM subtrees.
            let children = new
                .children(new_key)
                .iter()
                .filter(|&child| !removed_keys.contains(child));
            if key != new_key || !old.children(key).iter().eq(children) {
                return Err("script dynamic structure".into());
            }
            for &child in old.children(key) {
                if !elements.contains(&child)
                    && (old.style(child) != new.style(child)
                        || old.text_style(child) != new.text_style(child)
                        || old.text(child) != new.text(child))
                {
                    return Err("script dynamic structure".into());
                }
            }
            if updated.tree().has_measured_leaf(new_key) != laid.job.tree().has_measured_leaf(key) {
                return Err("script dynamic leaf".into());
            }
            let new_style = updated.tree().style(new_key);
            if *new_style != prev_styles[i] {
                let has_calc = new_style
                    .size
                    .iter()
                    .chain(&new_style.min_size)
                    .chain(&new_style.max_size)
                    .chain(&new_style.margin)
                    .chain(&new_style.padding)
                    .chain(&new_style.inset)
                    .chain(&new_style.gap)
                    .chain([&new_style.flex_basis])
                    .any(|v| matches!(v, LengthValue::Calc(_)));
                if has_calc {
                    return Err("script dynamic calc".into());
                }
            }
        }
        laid.job.set_shaper(Some(Box::new(updated.shaper.clone())));
        for (i, &key) in live {
            let new_key = updated.nodes[i];
            let new_style = updated.tree().style(new_key).clone();
            if new_style != prev_styles[i] {
                laid.job.txn_set_style(key, new_style.clone());
                prev_styles[i] = new_style;
            }
            let new_ts = updated.tree().text_style(new_key).clone();
            if new_ts != *laid.job.tree().text_style(key) {
                laid.job.txn_set_text_style(key, new_ts);
            }
            let text = updated.tree().text(new_key);
            if text != laid.job.tree().text(key) {
                laid.job.txn_set_text(key, text.to_owned());
            }
        }
        *hidden = updated.hidden;
        laid.lines = updated.lines;
        *rtl = updated.rtl;
        Ok(())
    }

    for action in &doc.actions {
        let reads_layout = matches!(
            action,
            ScriptAction::ForceLayout
                | ScriptAction::Check { .. }
                | ScriptAction::CheckTargets { .. }
        );
        if reads_layout
            && (styles_dirty
                || changed_field.is_some()
                || loaded_image.is_some()
                || temporary.is_some()
                || !pending_removals.is_empty())
        {
            laid.job.begin_txn();
            if let Some(index) = changed_field.take() {
                // Fixed field sizing depends on the column count even after a
                // value edit. Revalidate the measured leaf at the next read.
                let metrics = model::field_metrics(&doc.elements[index])?;
                laid.job.txn_set_leaf(nodes[index], Some(Rc::new(metrics)));
            }
            if let Some((index, src)) = loaded_image.take() {
                crate::replaced::load_png(&mut laid.job, nodes[index], src, path, files)?;
            }
            if let Some((grid, size)) = temporary.take() {
                let child = laid.job.txn_insert(
                    Some(grid),
                    BoxStyle {
                        size,
                        ..Default::default()
                    },
                );
                laid.job.txn_remove_begin(child);
                while !laid.job.txn_remove_step() {}
            }
            if styles_dirty {
                apply_styles(
                    doc,
                    path,
                    files,
                    font,
                    &mut faces,
                    &nodes,
                    &mut laid,
                    &mut prev_styles,
                    &mut hidden,
                    &mut rtl,
                    &initial_reading,
                    &inline_overrides,
                    &removed,
                )?;
            }
            for &item in pending_removals.iter().rev() {
                laid.job.txn_remove_begin(nodes[item]);
                while !laid.job.txn_remove_step() {}
            }
            if let Err(reason) = publish(&mut laid, nodes[0])? {
                return Ok((
                    Outcome::Refused(format!("{reason:?}")),
                    Reading::default(),
                    area,
                    html_reading,
                ));
            }
            for &root in &pending_removals {
                removed.extend(root..root + subtree[root]);
            }
            pending_removals.clear();
            styles_dirty = false;
        }
        let indices = match action {
            ScriptAction::SetInputValue(index) => {
                changed_field = Some(*index);
                continue;
            }
            ScriptAction::LoadImage { index, src } => {
                loaded_image = Some((*index, src.as_str()));
                continue;
            }
            ScriptAction::TemporaryGridItem { grid, size } => {
                let key = nodes[*grid];
                let tree = laid.job.tree();
                if hidden[*grid]
                    || !crate::model_names::grid(tree.style(key).display)
                    || !tree.children(key).is_empty()
                {
                    return Err("script".into());
                }
                temporary = Some((key, size.map(LengthValue::Px)));
                continue;
            }
            ScriptAction::Flex(Edit::AutoHeight { blocks, .. }) => {
                for &block in blocks {
                    inline_overrides
                        .entry(block)
                        .or_default()
                        .insert("height".into(), "auto".into());
                }
                styles_dirty = true;
                continue;
            }
            ScriptAction::Flex(Edit::Remove(items)) => {
                pending_removals
                    .extend(items.iter().copied().filter(|item| !removed.contains(item)));
                continue;
            }
            ScriptAction::Flex(Edit::Borders { items, value }) => {
                for &item in items {
                    inline_overrides
                        .entry(item)
                        .or_default()
                        .insert("border-width".into(), value.clone());
                }
                styles_dirty = true;
                continue;
            }
            ScriptAction::Flex(Edit::Padding { item, value }) => {
                inline_overrides
                    .entry(*item)
                    .or_default()
                    .insert("padding".into(), value.clone());
                styles_dirty = true;
                continue;
            }
            ScriptAction::SetStyle {
                target,
                prop,
                value,
            } => {
                let idx = resolve_target(target)?;
                if let Some(pending) = &mut grids {
                    pending.remove(&idx);
                }
                // CSSOM leaves the previous inline value intact on a parse error.
                if prop == "grid-auto-flow" && crate::css::invalid_auto_flow(value) {
                    continue;
                }
                inline_overrides
                    .entry(idx)
                    .or_default()
                    .insert(prop.clone(), value.clone());
                styles_dirty = true;
                continue;
            }
            ScriptAction::WidthClass { index, width, .. } => {
                inline_overrides
                    .entry(*index)
                    .or_default()
                    .insert("width".into(), width.clone());
                styles_dirty = true;
                continue;
            }
            ScriptAction::SetDataAttr {
                target,
                attr,
                value,
            } => {
                let idx = resolve_target(target)?;
                attr_overrides
                    .entry(idx)
                    .or_default()
                    .insert(attr.clone(), value.clone());
                continue;
            }
            ScriptAction::SetViewportSize {
                target,
                axis,
                deduction,
            } => {
                let mut size = f64::from(crate::VIEWPORT[*axis]);
                if let Some((id, factor)) = deduction {
                    let probe = doc.unique_id(id).ok_or("script")?;
                    let width = crate::compare::width_difference(
                        doc,
                        &nodes,
                        &hidden,
                        &laid,
                        probe,
                        Display::Block,
                        Overflow::Scroll,
                    )?;
                    size -= f64::from(*factor) * width;
                }
                let attr = ["data-expected-width", "data-expected-height"][*axis];
                attr_overrides
                    .entry(resolve_target(target)?)
                    .or_default()
                    .insert(attr.into(), size.to_string());
                continue;
            }
            ScriptAction::SetMeasuredSizes {
                probe,
                base,
                targets,
            } => {
                let gap = crate::compare::width_difference(
                    doc,
                    &nodes,
                    &hidden,
                    &laid,
                    *probe,
                    Display::InlineBlock,
                    Overflow::Auto,
                )?;
                for target in targets {
                    let size = f64::from(*base) + if target.add_gap { gap } else { 0. };
                    let attr = ["data-expected-width", "data-expected-height"][target.axis];
                    attr_overrides
                        .entry(target.index)
                        .or_default()
                        .insert(attr.into(), size.to_string());
                }
                continue;
            }
            ScriptAction::SelectMeasurements { probe, targets } => {
                let multiple = doc.elements[*probe].attrs.contains_key("multiple");
                let measure = |laid: &LaidOut| {
                    crate::compare::client_size(doc, &nodes, &hidden, laid, *probe)
                };
                // Saved values precede every row edit. A direct clientHeight
                // read flushes the new native size before the next iteration.
                let saved = measure(&laid)?;
                for target in targets {
                    let size = if let Some(rows) = target.rows {
                        let natural = model::select_size(multiple, rows)?;
                        laid.job.begin_txn();
                        laid.job.txn_set_leaf(
                            nodes[*probe],
                            Some(Rc::new(LeafMetrics::fixed(natural))),
                        );
                        if let Err(reason) = publish(&mut laid, nodes[0])? {
                            return Ok((
                                Outcome::Refused(format!("{reason:?}")),
                                Reading::default(),
                                area,
                                html_reading,
                            ));
                        }
                        measure(&laid)?[1]
                    } else {
                        saved[target.axis]
                    };
                    let attr =
                        ["data-expected-client-width", "data-expected-client-height"][target.axis];
                    attr_overrides
                        .entry(target.index)
                        .or_default()
                        .insert(attr.into(), size.to_string());
                }
                continue;
            }
            ScriptAction::ForceLayout => continue,
            ScriptAction::Check { selectors, .. } => {
                let indices = doc.select_indices(selectors);
                if let Some(ScriptAction::SetViewportSize { target, .. }) = doc.actions.first() {
                    if !indices.contains(&resolve_target(target)?) {
                        return Err("unchecked target".into());
                    }
                }
                indices
            }
            ScriptAction::CheckTargets { targets } => {
                // A generated ID selects one element. A phase class can select
                // several elements, which the checker visits in document order.
                let mut indices = targets
                    .iter()
                    .map(resolve_target)
                    .collect::<Result<Vec<_>, _>>()?;
                indices.sort_unstable();
                indices.dedup();
                indices
            }
        };
        let mut visit_lists = Vec::with_capacity(indices.len());
        for idx in indices.into_iter().filter(|i| !removed.contains(i)) {
            let parent = doc.elements[idx].parent;
            total_visits += usize::from(parent.is_some()) + subtree[idx];
            if total_visits > crate::document::MAX_VISITS {
                return Err("checker visits".into());
            }
            total.harness_tests += 1;
            let children = (idx..idx + subtree[idx]).filter(|i| !removed.contains(i));
            visit_lists.push(parent.into_iter().chain(children).collect());
        }
        let checks = Checks::from_visits_with_overrides(
            doc,
            laid.job.tree(),
            &nodes,
            &hidden,
            &visit_lists,
            &attr_overrides,
            Progress::Script {
                pending: grids.as_ref(),
                after_first,
            },
        )?;
        after_first = true;
        let step = checks.compare(doc, &nodes, &hidden, rtl, &laid, &select)?;
        total.elements += step.elements;
        total.expectations += step.expectations;
        if total.difference.is_none() {
            total.difference = step.difference;
        }
    }

    let outcome = total
        .difference
        .clone()
        .map_or(Outcome::Matched, Outcome::Differs);
    Ok((outcome, total, area, html_reading))
}
