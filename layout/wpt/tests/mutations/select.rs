//! A select can supply client sizes to other controls. Only its row
//! count changes, and neither that edit nor the dataset writes can
//! affect a selector in the cascade or the final check.

use super::{
    css_name, js_space, stable_targets, Document, Input, ParsedScript, ScriptAction, Selectors,
    MAX_ACTIONS,
};
use std::collections::BTreeSet;

pub struct Target {
    pub index: usize,
    pub axis: usize,
    pub rows: Option<u16>,
}

impl<'a> Input<'a> {
    fn copy_rows(&mut self, item: &str, reference: &str) -> Option<u16> {
        self.exact_word(reference)?;
        self.expect(".size")?;
        self.expect("=")?;
        self.exact_word(item)?;
        self.expect(".size")?;
        self.expect("||")?;
        let (literal, rest) = self.0.split_once(';')?;
        let literal = literal.trim_matches(js_space);
        let fallback = literal.parse::<u16>().ok()?;
        self.0 = rest;
        (literal == fallback.to_string()).then_some(fallback)
    }

    fn select_loop(&mut self, doc: &Document<'_>) -> Option<(&'a str, Vec<usize>)> {
        self.exact_word("for")?;
        self.expect("(")?;
        self.exact_word("let")?;
        let item = self.name()?;
        self.exact_word("of")?;
        self.expect("document.querySelectorAll(")?;
        let query = self.literal()?;
        if !query.strip_prefix('.')?.split('.').all(css_name) {
            return None;
        }
        self.expect("))")?;
        self.expect("{")?;
        let indices = doc.select_indices(&Selectors::parse(query).ok()?);
        (!indices.is_empty()).then_some((item, indices))
    }
}

pub(crate) fn measurements(source: &str, doc: &Document<'_>) -> Option<ParsedScript> {
    let mut input = Input(source);
    let mut names = BTreeSet::new();
    let reference = input.global_binding("const", &mut names)?;
    input.expect("document.getElementById(")?;
    let id = input.literal()?;
    input.expect(");")?;
    let probe = doc.unique_id(id)?;
    if !css_name(id) || doc.elements[probe].name != "select" || !stable_targets(doc) {
        return None;
    }
    let mut saved = [None; 2];
    while Input(input.0).word() == Some("const") {
        let name = input.global_binding("const", &mut names)?;
        input.exact_word(reference)?;
        input.expect(".")?;
        let axis = match input.word()? {
            "clientWidth" => 0,
            "clientHeight" => 1,
            _ => return None,
        };
        if saved[axis].replace(name).is_some() {
            return None;
        }
        input.expect(";")?;
    }
    let mut targets = Vec::new();
    let mut writes = BTreeSet::new();
    let mut remaining = MAX_ACTIONS - 1 - saved.iter().flatten().count();
    while Input(input.0).word() == Some("for") {
        let (item, indices) = input.select_loop(doc)?;
        if names.contains(item) {
            return None;
        }
        let fallback = if Input(input.0).word()? == reference {
            Some(input.copy_rows(item, reference)?)
        } else {
            None
        };
        input.exact_word(item)?;
        input.expect(".dataset.")?;
        let axis = match input.word()? {
            "expectedClientWidth" if fallback.is_none() => 0,
            "expectedClientHeight" => 1,
            _ => return None,
        };
        input.expect("=")?;
        if fallback.is_some() {
            input.exact_word(reference)?;
            input.expect(".clientHeight")?;
        } else {
            input.exact_word(saved[axis]?)?;
        }
        input.expect(";")?;
        input.expect("}")?;
        // Each write from a fresh measurement also sets size and reads clientHeight.
        let cost = if fallback.is_some() { 3 } else { 1 };
        remaining = remaining.checked_sub(cost * indices.len())?;
        for index in indices {
            if !writes.insert((index, axis)) {
                return None;
            }
            let size = doc.elements[index].size_or_cols()?;
            let rows = fallback.map(|default| if size == 0 { default } else { size });
            targets.push(Target { index, axis, rows });
        }
    }
    let selectors = crate::document::final_check(input.0).ok()?;
    let checked = doc.select_indices(&selectors);
    if targets.is_empty()
        || !selectors.class_list()
        || checked
            .iter()
            .any(|&i| i == probe || doc.elements[i].name != "select")
        || targets
            .iter()
            .any(|t| checked.binary_search(&t.index).is_err())
    {
        return None;
    }
    Some(ParsedScript {
        actions: vec![
            ScriptAction::SelectMeasurements { probe, targets },
            ScriptAction::Check {
                selectors,
                done: true,
            },
        ],
        has_done_call: false,
        guards: vec![],
        grid_resize: None,
    })
}
