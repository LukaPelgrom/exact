//! Save both published client dimensions of each template. The copies
//! receive those values before their own, independent layout.
use super::*;
use crate::{compare::client_size, mutations::construct::Measurements};

fn children(doc: &Document<'_>, group: usize) -> Vec<usize> {
    doc.elements[group]
        .children
        .iter()
        .filter_map(|child| match child {
            Child::Element(i) => Some(*i),
            Child::Text(_) => None,
        })
        .collect()
}

fn contained(case: &model::Case, items: &[usize]) -> Result<(), String> {
    for &i in items {
        let style = case.tree().style(case.nodes[i]);
        if case.hidden[i]
            || style.size != [LengthValue::Keyword(SizeKeyword::MaxContent); 2]
            || style.size_containment().is_none()
        {
            return Err("template size".into());
        }
    }
    Ok(())
}

impl Measurements {
    pub(crate) fn measure(
        &self,
        doc: &Document<'_>,
        path: &str,
        files: &Files,
        font: &Font<'_>,
        copies: &model::Case,
        writes: &mut crate::compare::AttributeWrites,
    ) -> Result<Result<String, LayoutRefusal>, String> {
        let group = doc.constructed.range.start;
        let targets = children(doc, group);
        let first = doc.measurement_tree(&self.samples[0]);
        let second = doc.measurement_tree(&self.samples[1]);
        let items = children(&first, group);
        if items.len() * self.sources.len() != targets.len()
            || !doc
                .checked
                .iter()
                .map(|visits| visits.get(1))
                .eq(targets.iter().map(Some))
        {
            return Err("template targets".into());
        }
        let mut initial = model::convert(&first, path, files, font)?;
        let changed = model::convert(&second, path, files, font)?;
        contained(&initial, &items)?;
        contained(&changed, &items)?;
        contained(copies, &targets)?;
        if initial.nodes != changed.nodes || initial.reading.before != changed.reading.before {
            return Err("template structure".into());
        }
        // Only the intrinsic overrides may change between reads. Class-only
        // selectors and two max-content sizes isolate each sibling, so we
        // can publish all templates at the same point in their iterations.
        for &i in &items {
            let key = initial.nodes[i];
            let mut style = initial.tree().style(key).clone();
            *style.size_containment_mut() = *changed.tree().style(key).size_containment().unwrap();
            if style != *changed.tree().style(key)
                || initial.tree().children(key) != changed.tree().children(key)
                || initial.tree().text_style(key) != changed.tree().text_style(key)
            {
                return Err("template style".into());
            }
        }
        let initial_styles = std::mem::take(&mut initial.reading);
        let mut laid = match initial.run() {
            Ok(laid) => laid,
            Err(LayoutRefusal::InvalidLength(_)) => return Err("length out of range".into()),
            Err(reason) => return Ok(Err(reason)),
        };
        let read = |sample: &Document<'_>, laid: &LaidOut| {
            items
                .iter()
                .map(|&i| client_size(sample, &changed.nodes, &changed.hidden, laid, i))
                .collect::<Result<Vec<_>, _>>()
        };
        let saved = read(&first, &laid)?;
        laid.job.begin_txn();
        for &i in &items {
            let key = changed.nodes[i];
            laid.job
                .txn_set_style(key, changed.tree().style(key).clone());
        }
        if let Err(reason) = publish(&mut laid, changed.nodes[0])? {
            return Ok(Err(reason));
        }
        let sizes = [saved, read(&second, &laid)?];
        for (i, batch) in targets.chunks_exact(self.sources.len()).enumerate() {
            for (&index, sources) in batch.iter().zip(&self.sources) {
                for (axis, attr) in ["data-expected-client-width", "data-expected-client-height"]
                    .into_iter()
                    .enumerate()
                {
                    let value = sizes[sources[axis]][i][axis];
                    writes
                        .entry(index)
                        .or_default()
                        .insert(attr.into(), value.to_string());
                }
            }
        }
        Ok(Ok(self.measured_html(
            doc,
            &copies.reading,
            &targets,
            &items,
            [&initial_styles, &changed.reading],
        )))
    }
}
